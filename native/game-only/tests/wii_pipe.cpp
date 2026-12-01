// Real Windows pipe sender/RetroArch reader regression, no emulator or hardware.
#include <windows.h>
#include <cassert>
#include <chrono>
#include <thread>
#include <functional>
#include <iostream>
#include "../../../local/retroarch-game-only-source/libretro-common/include/libretro.h"
#include "../RetroArch/input/multiconsole_pipe.h"
#include "../Sunshine/src/platform/windows/game_input.h"
using json=nlohmann::json;
void eventually(const std::function<bool()> &test){for(int n=0;n<200;++n){mc_pipe_poll();if(test())return;Sleep(10);}assert(false);}
int state(unsigned port,unsigned device,unsigned index,unsigned id){int16_t value=-1;assert(mc_pipe_state(port,device,index,id,&value));return value;}
json sample(std::string id){return {{"device",id},{"sequence",1u},{"age_ms",0u},{"buttons",8u},{"accel_valid",true},{"gyro_valid",true},{"accel",{.25,.5,1.}},{"gyro",{1.,2.,3.}},{"ir",json::array({json::array({.25,.75}),nullptr,nullptr,nullptr})},{"stick",{.5,-.5}},{"nunchuk_buttons",1u},{"nunchuk_connected",true},{"nunchuk_age_ms",0u},{"nunchuk_accel_valid",true},{"nunchuk_accel",{2.,3.,4.}}};}
json frame(json lease,unsigned seq,json samples){return {{"v",2},{"session",lease["session"]},{"epoch",lease["epoch"]},{"sequence",seq},{"samples",samples}};}
int main(){
  auto window=CreateWindowExW(WS_EX_NOACTIVATE,L"STATIC",L"MultiConsole Wii transport validation",WS_OVERLAPPEDWINDOW|WS_VISIBLE,30,30,320,180,nullptr,nullptr,GetModuleHandleW(nullptr),nullptr);assert(window);
  FILETIME created{},exit{},kernel{},user{};assert(GetProcessTimes(GetCurrentProcess(),&created,&exit,&kernel,&user));
  auto pid=std::to_string(GetCurrentProcessId());auto ticks=std::to_string((uint64_t(created.dwHighDateTime)<<32)|created.dwLowDateTime);
  _putenv_s("MULTICONSOLE_GAME_PID",pid.c_str());_putenv_s("MULTICONSOLE_GAME_CREATED",ticks.c_str());
  _putenv_s("MULTICONSOLE_PLAYER_LIMIT","4");_putenv_s("MULTICONSOLE_WII_MASK","15");_putenv_s("MULTICONSOLE_WII_LOCAL_MASK","3");_putenv_s("MULTICONSOLE_WII_NUNCHUK_MASK","8");
  std::string token(64,'a');token.replace(0,pid.size(),pid);_putenv_s("MULTICONSOLE_GAME_INPUT_PIPE",token.c_str());mc_pipe_init();assert(mc_pipe.wii_mask==15);
  const auto a=std::string(64,'a'),b=std::string(64,'b'),c=std::string(64,'c'),d=std::string(64,'d');int owner;
  {
    multiconsole::game_input_t sender;assert(sender.attach(&owner,"friend"));
    auto host=sender.wii.lease("@host"),guest=sender.wii.lease("friend");
    assert(sender.wii.update("@host",frame(host,1,{sample(a),sample(b)})));assert(sender.wii.update("friend",frame(guest,1,{sample(c),sample(d)})));
    assert(sender.wii.configure(json::array({json{{"uuid","@host"},{"device",a}},json{{"uuid","@host"},{"device",b}},json{{"uuid","friend"},{"device",c}},json{{"uuid","friend"},{"device",d}}})));
    host=sender.wii.lease("@host");guest=sender.wii.lease("friend");
    assert(sender.wii.update("@host",frame(host,1,{sample(a),sample(b)})));assert(sender.wii.update("friend",frame(guest,1,{sample(c),sample(d)})));
    eventually([]{return state(3,RETRO_DEVICE_JOYPAD,0,8)==1;});
    for(unsigned p=0;p<4;++p){assert(state(p,RETRO_DEVICE_JOYPAD,0,8)==1);assert(state(p,RETRO_DEVICE_POINTER,0,RETRO_DEVICE_ID_POINTER_PRESSED)==1);assert(state(p,RETRO_DEVICE_POINTER,1,RETRO_DEVICE_ID_POINTER_PRESSED)==0);assert(state(p,RETRO_DEVICE_POINTER,0,RETRO_DEVICE_ID_POINTER_X)==8192);assert(mc_pipe_sensor(p,RETRO_SENSOR_GYROSCOPE_Y)==2);}
    assert(state(3,RETRO_DEVICE_ANALOG,0,0)==16384);assert(state(2,RETRO_DEVICE_ANALOG,0,0)==16384);
    assert(mc_pipe_sensor(3,0x100)==2 && mc_pipe_sensor(3,0x101)==3 && mc_pipe_sensor(3,0x102)==4);
    assert(mc_pipe_sensor(0,0x100)==2 && mc_pipe_sensor(0,0x102)==4);
    assert(mc_pipe_sensor(0,0x103)==1 && mc_pipe_sensor(3,0x103)==1);
    assert(mc_pipe_sensor(3,RETRO_SENSOR_ACCELEROMETER_X)==.25f);
    assert(mc_pipe.sequence>0);
    eventually([]{return state(3,RETRO_DEVICE_JOYPAD,0,8)==0;}); // Source ages despite continuing pipe heartbeat.
    assert(mc_pipe_sensor(3,0x100)==0 && mc_pipe_sensor(3,0x102)==1);
    assert(mc_pipe_sensor(3,0x103)==0);
    assert(state(3,RETRO_DEVICE_POINTER,0,RETRO_DEVICE_ID_POINTER_PRESSED)==0);assert(mc_pipe_sensor(3,RETRO_SENSOR_GYROSCOPE_Y)==0);
  }
  eventually([]{return mc_pipe.sequence==0;});
  auto name="\\\\.\\pipe\\MultiConsoleGame-"+token;
  HANDLE pipe=CreateFileA(name.c_str(),GENERIC_WRITE,0,nullptr,OPEN_EXISTING,0,nullptr);assert(pipe!=INVALID_HANDLE_VALUE);
  unsigned char packet[304]{};memcpy(packet,"MCWI\2\4\0\0",8);uint32_t seq=10,mask=15;memcpy(packet+8,&seq,4);memcpy(packet+12,&mask,4);memcpy(packet+272,mc_pipe.token,32);packet[17]=1;
  DWORD bytes;assert(WriteFile(pipe,packet,sizeof(packet),&bytes,nullptr));eventually([]{return mc_pipe.sequence==10;});assert(state(0,RETRO_DEVICE_JOYPAD,0,8)==1);
  assert(WriteFile(pipe,packet,sizeof(packet),&bytes,nullptr));eventually([]{return mc_pipe.sequence==0;});assert(state(0,RETRO_DEVICE_JOYPAD,0,8)==0);CloseHandle(pipe);
  DestroyWindow(window);std::cout<<"PASS: actual four-port pipe, buttons, independent pointer objects, gyro/accel, Nunchuk axes, sample expiry and receiver replay rejection\n";
}
