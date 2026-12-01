#include "../Sunshine/src/platform/windows/game_capture.h"
#include <cassert>
#include <iostream>
int main() {
  _putenv_s("MULTICONSOLE_LOBBY","1");_putenv_s("MULTICONSOLE_GAME_PID","0");_putenv_s("MULTICONSOLE_GAME_CREATED","0");
  assert(!multiconsole::game_ready());assert(!multiconsole::game_target().valid());
  auto window=CreateWindowExW(WS_EX_NOACTIVATE,L"STATIC",L"Lobby capture identity test",WS_OVERLAPPEDWINDOW|WS_VISIBLE,20,20,320,180,nullptr,nullptr,GetModuleHandleW(nullptr),nullptr);assert(window);
  FILETIME created{},exit{},kernel{},user{};assert(GetProcessTimes(GetCurrentProcess(),&created,&exit,&kernel,&user));
  const auto pid=std::to_string(GetCurrentProcessId()),ticks=std::to_string((uint64_t(created.dwHighDateTime)<<32)|created.dwLowDateTime);
  assert(!multiconsole::bind_game(std::make_unique<multiconsole::game_target_t>(pid.c_str(),"1")));
  assert(!multiconsole::game_ready());
  assert(multiconsole::bind_game(std::make_unique<multiconsole::game_target_t>(pid.c_str(),ticks.c_str())));
  assert(multiconsole::game_ready()&&multiconsole::game_target().window==window);
  assert(!multiconsole::bind_game(std::make_unique<multiconsole::game_target_t>(pid.c_str(),ticks.c_str())));
  DestroyWindow(window);assert(!multiconsole::game_target().valid());
  std::cout<<"PASS: waiting room has no capture, PID creation identity required, one-time game-only bind\n";
}
