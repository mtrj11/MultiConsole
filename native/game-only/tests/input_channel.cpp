// End-to-end Windows named-pipe and four-player isolation regression.
#include <windows.h>
#include <cstdio>
#include <cassert>
#include <chrono>
#include <thread>
#include <functional>
#include <string>
#include "../../../local/retroarch-game-only-source/libretro-common/include/libretro.h"
#include "../../../local/retroarch-game-only-source/input/multiconsole_pipe.h"
#include "../../../local/sunshine-game-only-source/src/platform/windows/game_input.h"

static void eventually(const std::function<bool()> &condition) {
  for (int i=0; i<150; ++i) {
    mc_pipe_poll();
    if (condition()) return;
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
  }
  assert(!"Input state did not arrive");
}
static int button(unsigned port, unsigned id) {
  int16_t result = -1;
  assert(mc_pipe_state(port, RETRO_DEVICE_JOYPAD, 0, id, &result));
  return result;
}

int main() {
  auto window = CreateWindowExW(WS_EX_NOACTIVATE, L"STATIC", L"MultiConsole input validation",
      WS_OVERLAPPEDWINDOW | WS_VISIBLE, 30, 30, 400, 240, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
  assert(window);
  auto process = GetCurrentProcess();
  FILETIME created{}, exit{}, kernel{}, user{};
  assert(GetProcessTimes(process, &created, &exit, &kernel, &user));
  auto creation = (uint64_t(created.dwHighDateTime)<<32) | created.dwLowDateTime;
  auto pid = std::to_string(GetCurrentProcessId());
  auto ticks = std::to_string(creation);
  _putenv_s("MULTICONSOLE_GAME_PID", pid.c_str());
  _putenv_s("MULTICONSOLE_GAME_CREATED", ticks.c_str());
  _putenv_s("MULTICONSOLE_PLAYER_LIMIT", "4");
  _putenv_s("MULTICONSOLE_GUEST_DEVICES", "-1,-1,-1");
  std::string token(64,'a');
  token.replace(0,pid.size(),pid);
  _putenv_s("MULTICONSOLE_GAME_INPUT_PIPE", token.c_str());
  mc_pipe_init();
  assert(mc_pipe.enabled && mc_pipe.phase > 0);
  int a=1,b=2,c=3,d=4,b_reconnected=5;
  {
    multiconsole::game_input_t input;
    assert(input.attach(&a,"guest-a")==2);
    assert(input.attach(&b,"guest-b")==3);
    assert(input.attach(&c,"guest-c")==4);
    assert(input.attach(&d,"guest-d")==0);
    assert(input.attach(&b_reconnected,"guest-b")==0);
    input.key(&a,0x58,false); // A on P2
    input.key(&b,0x5a,false); // B on P3
    input.key(&c,0x0d,false); // Start on P4
    eventually([&]{return button(1,8)&&button(2,0)&&button(3,3);});
    assert(!button(1,0)&&!button(2,8)&&!button(3,8));
    int16_t host=123;
    assert(!mc_pipe_state(0,RETRO_DEVICE_JOYPAD,0,8,&host)&&host==123);
    input.clear(&b);
    eventually([&]{return !button(2,0);});
    assert(button(1,8)&&button(3,3));
    assert(input.attach(&b_reconnected,"guest-b")==3);
    input.key(&b_reconnected,0x53,false); // X on P3
    input.key(&b,0x5a,false); // stale old connection
    input.clear(&b); // delayed reset from old connection
    eventually([&]{return button(2,9);});
    assert(!button(2,0));
    auto players = input.status()["players"];
    players[2]["controller"]=0;
    assert(input.configure(players));
    input.pad(&c,0,0x1000,255,0,1000,2000,-3000,-32768);
    eventually([&]{return button(3,8)&&button(3,12);});
    assert(!button(3,3));
    int16_t axis=0;
    assert(mc_pipe_state(3,RETRO_DEVICE_ANALOG,0,1,&axis)&&axis==-2000);
    assert(mc_pipe_state(3,RETRO_DEVICE_ANALOG,1,1,&axis)&&axis==32767);
    auto duplicate=players; duplicate[1]["uuid"]="guest-a";
    assert(!input.configure(duplicate));
    auto drop=players; drop[1]["uuid"]="";
    assert(!input.configure(drop));
    std::swap(players[0]["uuid"],players[1]["uuid"]);
    assert(input.configure(players));
    input.key(&a,0x58,false);
    eventually([&]{return button(2,8);});
    assert(!button(1,8));
    // Each paired guest owns its own layout, even after moving player slots.
    auto keys = nlohmann::json::parse("[66,90,83,65,161,13,38,40,37,39,81,87,69,82,84,89,74,76,73,75,52,54,56,53]");
    assert(input.keyboard("guest-a",keys));
    eventually([&]{return !button(2,8);});
    input.key(&a,0x58,false); // replaced binding must not press anything
    input.key(&b_reconnected,0x58,false); // another guest keeps default X
    eventually([&]{return button(1,8);});
    assert(!button(2,8));
    input.key(&a,0x42,false);
    eventually([&]{return button(2,8);});
    auto bad_keys = keys; bad_keys[0]=bad_keys[1]; assert(!input.keyboard("guest-a",bad_keys));
    bad_keys[0]=0x7bu; assert(!input.keyboard("guest-a",bad_keys));
    // A real minimized window must preserve process identity and guest input.
    ShowWindow(window, SW_MINIMIZE);
    assert(IsIconic(window) && multiconsole::game_target().valid());
    input.key(&a,0x42,true);
    eventually([&]{return !button(2,8);});
    ShowWindow(window, SW_SHOWNOACTIVATE);
    assert(multiconsole::game_target().valid());
  }
  eventually([&]{return !button(1,8)&&!button(2,8)&&!button(3,8);});
  // Invalid token never refreshes heartbeat or supplies any controller state.
  auto name=std::string("\\\\.\\pipe\\MultiConsoleGame-")+token;
  HANDLE attacker=CreateFileA(name.c_str(),GENERIC_WRITE,0,nullptr,OPEN_EXISTING,0,nullptr);
  assert(attacker!=INVALID_HANDLE_VALUE);
  unsigned char bad[80]{}; memcpy(bad,"MCGP\2\3\0\0",8); bad[8]=1; bad[12]=255;
  DWORD written=0; assert(WriteFile(attacker,bad,80,&written,nullptr));
  mc_pipe_poll(); mc_pipe_poll();
  assert(!button(1,0));
  CloseHandle(attacker);
  // Target identity mismatch must fail before selecting any window.
  _putenv_s("MULTICONSOLE_GAME_CREATED","1");
  multiconsole::game_target_t wrong_identity;
  assert(!wrong_identity.valid());
  DestroyWindow(window);
  assert(!multiconsole::game_target().valid());
  std::puts("PASS: four players isolated; reconnect, reassignment, controller axes, invalid token, disconnect, target identity");
}
