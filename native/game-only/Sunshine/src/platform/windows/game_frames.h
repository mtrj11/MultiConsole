/**
 * @file game_frames.h
 * @brief Read only the launcher's emulator frame channel, independent of its HWND presentation.
 */
#pragma once
#include <Windows.h>
#include <d3d11.h>
#include <array>
#include <chrono>
#include <cstring>
#include <string>
#include <vector>
#include "game_capture.h"

namespace multiconsole {
  /** @brief Bounded local BGRA transport from RetroArch's final offscreen render target. */
  struct game_frames_t {
    static constexpr unsigned width = 1280, height = 720, bytes = width * height * 4;  ///< Fixed stream geometry.
    HANDLE mapping = nullptr, mutex = nullptr;  ///< Current-session Windows handles.
    const unsigned char *view = nullptr;  ///< Read-only mapped producer memory.
    ID3D11Texture2D *texture = nullptr;  ///< Owned GPU upload target.
    ID3D11DeviceContext *context = nullptr;  ///< Owned immediate context reference.
    std::vector<unsigned char> pixels;  ///< Private snapshot outside the transport lock.
    uint64_t sequence = 0, creation = 0;  ///< Last accepted frame and producer process creation time.
    std::chrono::steady_clock::time_point received = std::chrono::steady_clock::now();  ///< Bound stalled producers.

    /** @brief Release only resources owned by this capture instance. */
    ~game_frames_t() {
      if (texture) texture->Release();
      if (context) context->Release();
      if (view) UnmapViewOfFile(view);
      if (mapping) CloseHandle(mapping);
      if (mutex) CloseHandle(mutex);
    }

    /** @brief Open the randomly named local transport and create a fixed GPU texture. */
    bool init(ID3D11Device *device) {
      const char *token = std::getenv("MULTICONSOLE_GAME_INPUT_PIPE");
      if (!token || std::strlen(token) != 64 || !game_target().valid()) return false;
      for (const char *p = token; *p; ++p)
        if (!((*p >= '0' && *p <= '9') || (*p >= 'a' && *p <= 'f'))) return false;
      FILETIME created {}, exited {}, kernel {}, user {};
      if (!GetProcessTimes(game_target().process, &created, &exited, &kernel, &user)) return false;
      creation = (uint64_t(created.dwHighDateTime) << 32) | created.dwLowDateTime;
      for (int attempt = 0; attempt < 100 && game_target().valid(); ++attempt) {
        mapping = OpenFileMappingA(FILE_MAP_READ, FALSE, (std::string("Local\\MultiConsoleFrames-") + token).c_str());
        if (mapping) break;
        Sleep(100);
      }
      if (!mapping) return false;
      mutex = OpenMutexA(SYNCHRONIZE | MUTEX_MODIFY_STATE, FALSE, (std::string("Local\\MultiConsoleFrameLock-") + token).c_str());
      if (!mutex) return false;
      view = static_cast<const unsigned char *>(MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 64 + bytes));
      if (!view) return false;
      pixels.resize(bytes);
      D3D11_TEXTURE2D_DESC desc {};
      desc.Width = width; desc.Height = height; desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
      desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
      desc.Usage = D3D11_USAGE_DEFAULT;
      desc.BindFlags = D3D11_BIND_SHADER_RESOURCE;
      if (FAILED(device->CreateTexture2D(&desc, nullptr, &texture))) return false;
      device->GetImmediateContext(&context);
      return true;
    }

    /** @brief Read a new validated frame; return 1 for a frame, 0 for timeout, -1 for invalid/dead producer. */
    int next(std::chrono::milliseconds timeout, ID3D11Texture2D **out, uint64_t &time) {
      const auto deadline = std::chrono::steady_clock::now() + timeout;
      do {
        if (!game_target().valid()) return -1;
        if (std::chrono::steady_clock::now() - received > std::chrono::seconds(15)) return -1;
        const auto locked = WaitForSingleObject(mutex, 0);
        if (locked == WAIT_ABANDONED) { ReleaseMutex(mutex); return -1; }
        if (locked == WAIT_FAILED) return -1;
        if (locked == WAIT_OBJECT_0) {
          std::array<unsigned char, 64> header {};
          std::memcpy(header.data(), view, header.size());
          uint32_t w, h, stride, pid;
          uint64_t current, timestamp, producer;
          std::memcpy(&w, header.data() + 8, 4); std::memcpy(&h, header.data() + 12, 4);
          std::memcpy(&stride, header.data() + 16, 4); std::memcpy(&pid, header.data() + 20, 4);
          std::memcpy(&current, header.data() + 24, 8); std::memcpy(&timestamp, header.data() + 32, 8);
          std::memcpy(&producer, header.data() + 40, 8);
          const bool fresh = current > sequence;
          const bool valid = std::memcmp(header.data(), "MCFRAME1", 8) == 0 && w == width && h == height &&
            stride == width * 4 && pid == game_target().pid && producer == creation && timestamp != 0 &&
            std::memcmp(header.data() + 48, "\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0", 16) == 0;
          if (valid && fresh) std::memcpy(pixels.data(), view + 64, bytes);
          ReleaseMutex(mutex);
          if (current && !valid) return -1;
          if (valid && fresh) {
            sequence = current;
            received = std::chrono::steady_clock::now();
            time = timestamp;
            context->UpdateSubresource(texture, 0, nullptr, pixels.data(), width * 4, 0);
            texture->AddRef();
            *out = texture;
            return 1;
          }
        }
        if (std::chrono::steady_clock::now() >= deadline) break;
        Sleep(1);
      } while (true);
      return 0;
    }
  };
}
