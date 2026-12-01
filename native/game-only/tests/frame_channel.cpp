/** @file frame_channel.cpp @brief Regression tests for the emulator-only frame transport. */
#include <cassert>
#include <cstdio>
#include "../../../local/sunshine-game-only-source/src/platform/windows/game_frames.h"

int main() {
  HWND window = CreateWindowExW(WS_EX_NOACTIVATE, L"STATIC", L"MultiConsole frame validation",
    WS_OVERLAPPEDWINDOW | WS_VISIBLE, 30, 30, 400, 240, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
  assert(window);
  FILETIME created {}, exited {}, kernel {}, user {};
  assert(GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user));
  uint64_t creation = (uint64_t(created.dwHighDateTime) << 32) | created.dwLowDateTime;
  std::string pid = std::to_string(GetCurrentProcessId()), token(64, 'c');
  token.replace(0, pid.size(), pid);
  _putenv_s("MULTICONSOLE_GAME_PID", pid.c_str());
  _putenv_s("MULTICONSOLE_GAME_CREATED", std::to_string(creation).c_str());
  _putenv_s("MULTICONSOLE_GAME_INPUT_PIPE", token.c_str());
  using Frames = multiconsole::game_frames_t;
  HANDLE mutex = CreateMutexA(nullptr, FALSE, ("Local\\MultiConsoleFrameLock-" + token).c_str());
  HANDLE mapping = CreateFileMappingA(INVALID_HANDLE_VALUE, nullptr, PAGE_READWRITE, 0, 64 + Frames::bytes,
    ("Local\\MultiConsoleFrames-" + token).c_str());
  assert(mapping && mutex);
  auto view = static_cast<unsigned char *>(MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 64 + Frames::bytes));
  assert(view);
  ID3D11Device *device = nullptr;
  ID3D11DeviceContext *context = nullptr;
  assert(SUCCEEDED(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, 0, nullptr, 0,
    D3D11_SDK_VERSION, &device, nullptr, &context)));
  {
    Frames frames;
    assert(frames.init(device));
    ID3D11Texture2D *texture = nullptr;
    uint64_t timestamp = 0;
    assert(frames.next(std::chrono::milliseconds(0), &texture, timestamp) == 0);
    auto publish = [&](uint32_t width, uint64_t sequence, unsigned char color) {
      assert(WaitForSingleObject(mutex, 1000) == WAIT_OBJECT_0);
      memset(view, 0, 64); memcpy(view, "MCFRAME1", 8);
      uint32_t height = Frames::height, stride = Frames::width * 4, process = GetCurrentProcessId();
      LARGE_INTEGER now; QueryPerformanceCounter(&now);
      memcpy(view+8,&width,4); memcpy(view+12,&height,4); memcpy(view+16,&stride,4); memcpy(view+20,&process,4);
      memcpy(view+24,&sequence,8); memcpy(view+32,&now.QuadPart,8); memcpy(view+40,&creation,8);
      memset(view+64,color,Frames::bytes); ReleaseMutex(mutex);
    };
    publish(Frames::width,1,0x77);
    assert(frames.next(std::chrono::milliseconds(0), &texture, timestamp) == 1);
    D3D11_TEXTURE2D_DESC desc; texture->GetDesc(&desc);
    desc.Usage=D3D11_USAGE_STAGING; desc.BindFlags=0; desc.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
    ID3D11Texture2D *staging = nullptr;
    assert(SUCCEEDED(device->CreateTexture2D(&desc,nullptr,&staging)));
    context->CopyResource(staging,texture); texture->Release();
    D3D11_MAPPED_SUBRESOURCE pixels;
    assert(SUCCEEDED(context->Map(staging,0,D3D11_MAP_READ,0,&pixels)));
    assert(*static_cast<unsigned char *>(pixels.pData) == 0x77);
    context->Unmap(staging,0); staging->Release();
    ShowWindow(window,SW_MINIMIZE);
    assert(IsIconic(window));
    publish(Frames::width,2,0x33);
    assert(frames.next(std::chrono::milliseconds(0), &texture, timestamp) == 1); texture->Release();
    publish(0xffffffffu,3,0);
    assert(frames.next(std::chrono::milliseconds(0), &texture, timestamp) == -1);
    frames.received -= std::chrono::seconds(16);
    assert(frames.next(std::chrono::milliseconds(0), &texture, timestamp) == -1);
    DestroyWindow(window);
    assert(!multiconsole::game_target().valid());
  }
  context->Release(); device->Release();
  UnmapViewOfFile(view); CloseHandle(mapping); CloseHandle(mutex);
  puts("PASS: bounded game frames, GPU upload, advancing minimized frames, malformed geometry, stale producer, close");
}
