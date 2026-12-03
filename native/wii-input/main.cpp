// MultiConsole active Wii Remote acquisition helper. GPL-3.0-or-later.
// WiiUse performs report negotiation/calibration. Input is never injected into Windows.
#include <winsock2.h>
#include <windows.h>
#include <bluetoothapis.h>
#include <bthdef.h>
#include <bcrypt.h>
#include "wiiuse/wiiuse.h"
#include <nlohmann/json.hpp>
#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <iostream>
#include <map>
#include <mutex>
#include <string>
#include <thread>
using json=nlohmann::json;
std::atomic<bool> stopping=false;
std::mutex command_mutex;
std::map<std::string,unsigned> leds;
std::map<std::string,bool> nunchuks;
struct MouseTarget {
  HANDLE process = nullptr;
  unsigned pid = 0;
  double aspect = 16.0 / 9.0;
  ~MouseTarget() { if(process)CloseHandle(process); }
} mouse_target;

json mouse_position() {
  std::lock_guard lock(command_mutex);
  if(!mouse_target.process || WaitForSingleObject(mouse_target.process,0)!=WAIT_TIMEOUT)return nullptr;
  HWND window=GetForegroundWindow();DWORD pid=0;GetWindowThreadProcessId(window,&pid);
  POINT p;RECT r;
  if(pid!=mouse_target.pid || IsIconic(window) || !GetCursorPos(&p) || !ScreenToClient(window,&p) || !GetClientRect(window,&r) || r.right<=0 || r.bottom<=0)return nullptr;
  double width=r.right,height=r.bottom;
  if(width/height>mouse_target.aspect)width=height*mouse_target.aspect;
  else height=width/mouse_target.aspect;
  const double x=(p.x-(r.right-width)/2)/width,y=(p.y-(r.bottom-height)/2)/height;
  if(x<0 || x>1 || y<0 || y>1)return nullptr;
  return json{{"pid",mouse_target.pid},{"position",json::array({x,y})}};
}
std::string identity(const char *path) {
  std::string normalized(path);for(auto &c:normalized)c=std::tolower(static_cast<unsigned char>(c));
  BCRYPT_ALG_HANDLE alg=nullptr;unsigned char hash[32];
  if(BCryptOpenAlgorithmProvider(&alg,BCRYPT_SHA256_ALGORITHM,nullptr,0)<0)return {};
  const auto result=BCryptHash(alg,nullptr,0,reinterpret_cast<PUCHAR>(normalized.data()),normalized.size(),hash,32);
  BCryptCloseAlgorithmProvider(alg,0);if(result<0)return {};
  std::string out;const char *digits="0123456789abcdef";for(auto b:hash){out+=digits[b>>4];out+=digits[b&15];}return out;
}
void pair_remotes() {
  // Exact Nintendo names only. No pairing removal or driver replacement; enable HID service.
  while(!stopping) {
    BLUETOOTH_FIND_RADIO_PARAMS rp={sizeof(rp)};HANDLE radio=nullptr;
    auto radios=BluetoothFindFirstRadio(&rp,&radio);
    if(radios) {do {
      BLUETOOTH_RADIO_INFO ri={sizeof(ri)};BluetoothGetRadioInfo(radio,&ri);
      BLUETOOTH_DEVICE_SEARCH_PARAMS search={sizeof(search)};
      search.fReturnAuthenticated=TRUE;search.fReturnRemembered=TRUE;search.fReturnUnknown=TRUE;search.fReturnConnected=TRUE;
      search.fIssueInquiry=TRUE;search.cTimeoutMultiplier=1;search.hRadio=radio;
      BLUETOOTH_DEVICE_INFO d={sizeof(d)};auto found=BluetoothFindFirstDevice(&search,&d);
      if(found) {do {
        if(stopping)break;
        if(wcscmp(d.szName,L"Nintendo RVL-CNT-01") && wcscmp(d.szName,L"Nintendo RVL-CNT-01-TR"))continue;
        std::cerr<<"Wii Remote found: connected="<<d.fConnected<<" authenticated="<<d.fAuthenticated<<" remembered="<<d.fRemembered<<std::endl;
        if(d.fConnected)continue;
        if(!d.fAuthenticated) {
          WCHAR pin[6];for(unsigned i=0;i<6;++i)pin[i]=ri.address.rgBytes[i];
          auto auth=BluetoothAuthenticateDevice(nullptr,radio,&d,pin,6);
          std::cerr<<"Bluetooth authentication: "<<auth<<std::endl;
          if(auth==ERROR_SUCCESS) { GUID services[16]; DWORD count=16; auto result=BluetoothEnumerateInstalledServices(radio,&d,&count,services); std::cerr<<"Bluetooth services: "<<result<<std::endl; }
        }
        auto service=BluetoothSetServiceState(radio,&d,&HumanInterfaceDeviceServiceClass_UUID,BLUETOOTH_SERVICE_ENABLE);
        std::cerr<<"Bluetooth HID enable: "<<service<<std::endl;
      } while(BluetoothFindNextDevice(found,&d));BluetoothFindDeviceClose(found);}
      CloseHandle(radio);
    } while(!stopping && BluetoothFindNextRadio(radios,&radio));BluetoothFindRadioClose(radios);}
    for(unsigned i=0;i<10 && !stopping;++i)Sleep(100);
  }
}
int main() {
  HANDLE exclusive=CreateMutexW(nullptr,TRUE,L"Local\\MultiConsoleWiiInputProvider");
  if(!exclusive || GetLastError()==ERROR_ALREADY_EXISTS) {std::cout<<json{{"samples",json::array()},{"status","Another Wii controller connection is running. Stop it first."}}.dump()<<std::endl;return 1;}
  for(int level=0;level<4;++level)wiiuse_set_output(static_cast<wiiuse_loglevel>(level),stderr);
  auto wm=wiiuse_init(4);if(!wm)return 1;
  wiiuse_set_timeout(wm,4,2,10);
  std::thread commands([]{
    std::string line;char c;
    while(std::cin.get(c)) {
      if(c!='\n') {if(line.size()>=2048)break;line+=c;continue;}
      try {
        auto value=json::parse(line);line.clear();
        if(value.size()<2 || value.size()>3 || !value["leds"].is_object() || value["leds"].size()>4 || !value["nunchuk"].is_object() || value["nunchuk"].size()!=value["leds"].size())break;
        unsigned mouse_pid=0;double aspect=16.0/9.0;
        if(value.contains("mouse")) {
          auto m=value["mouse"];
          if(!m.is_object() || m.size()!=2 || !m["pid"].is_number_unsigned() || !m["aspect"].is_number())throw std::runtime_error("mouse");
          mouse_pid=m["pid"].get<unsigned>();aspect=m["aspect"].get<double>();
          if(!std::isfinite(aspect) || aspect<1 || aspect>3)throw std::runtime_error("aspect");
        } else if(value.size()!=2)throw std::runtime_error("command");
        std::map<std::string,unsigned> next;
        std::map<std::string,bool> extensions;
        for(auto it=value["leds"].begin();it!=value["leds"].end();++it) {
          if(it.key().size()!=64 || !it.value().is_number_unsigned())throw std::runtime_error("led");
          unsigned n=it.value().get<unsigned>();if(n!=1 && n!=2 && n!=4 && n!=8)throw std::runtime_error("led");next[it.key()]=n;
          if(!value["nunchuk"].contains(it.key()) || !value["nunchuk"][it.key()].is_boolean())throw std::runtime_error("extension");
          extensions[it.key()]=value["nunchuk"][it.key()].get<bool>();
        }
        std::lock_guard lock(command_mutex);leds=std::move(next);nunchuks=std::move(extensions);
        if(mouse_pid!=mouse_target.pid) {
          if(mouse_target.process)CloseHandle(mouse_target.process);
          mouse_target.process=mouse_pid?OpenProcess(SYNCHRONIZE,FALSE,mouse_pid):nullptr;
          mouse_target.pid=mouse_pid;
        }
        mouse_target.aspect=aspect;
      } catch(...) {break;}
    }
    stopping=true;
  });
  std::thread pairing(pair_remotes);
  std::array<bool,4> configured{};std::array<std::string,4> ids;
  std::array<ULONGLONG,4> extension_retry{};
  ULONGLONG scanned=0,emitted=0;
  while(!stopping) {
    auto now=GetTickCount64();
    if(now-scanned>2000) {wiiuse_find(wm,4,0);scanned=now;}
    wiiuse_poll(wm,4);
    for(unsigned i=0;i<4;++i) {
      if(!WIIMOTE_IS_CONNECTED(wm[i])) {configured[i]=false;continue;}
      if(!configured[i] && WIIMOTE_IS_SET(wm[i],WIIMOTE_STATE_HANDSHAKE_COMPLETE)) {
        ids[i]=identity(wm[i]->mc_path);
        wiiuse_set_flags(wm[i],WIIUSE_CONTINUOUS, WIIUSE_SMOOTHING|WIIUSE_ORIENT_THRESH);
        wiiuse_set_accel_threshold(wm[i],0);wiiuse_set_orient_threshold(wm[i],0);
        wiiuse_motion_sensing(wm[i],1);wiiuse_set_ir(wm[i],1);
        configured[i]=true;
      }
      // All four lights mean connected but unassigned; one light identifies a player.
      unsigned light=0xf0;{std::lock_guard lock(command_mutex);if(leds.contains(ids[i]))light=leds[ids[i]]<<4;}
      if(configured[i] && wm[i]->leds!=light)wiiuse_set_leds(wm[i],light);
      const int target=EXP_MOTION_PLUS_NUNCHUK; // Detect physical attachments even before a slot is chosen.
      if(configured[i] && WIIMOTE_IS_SET(wm[i],WIIMOTE_STATE_MPLUS_PRESENT) && wm[i]->exp.type!=target && now-extension_retry[i]>1500 && !WIIMOTE_IS_SET(wm[i],WIIMOTE_STATE_EXP_HANDSHAKE)) {
        wiiuse_set_motion_plus(wm[i],2);extension_retry[i]=now;
      }
    }
    // Discovery, polling and extension handshakes can block. Report timestamps
    // are recorded during that work, so measure freshness only after it ends.
    now=GetTickCount64();
    if(now-emitted>=20) {
      auto samples=json::array();
      for(unsigned i=0;i<4;++i) {
        auto *w=wm[i];if(!configured[i] || !WIIMOTE_IS_CONNECTED(w) || ids[i].empty())continue;
        const auto fresh=[now](uint64_t at){return at && now>=at && now-at<250;};
        const bool accel=fresh(w->mc_accel_time),gyro=fresh(w->mc_gyro_time) && (w->exp.type==EXP_MOTION_PLUS || w->exp.type==EXP_MOTION_PLUS_NUNCHUK);
        auto ir=json::array();for(unsigned p=0;p<4;++p) {
          const auto &dot=w->ir.dot[p];
          if(fresh(w->mc_ir_time) && dot.visible && dot.rx<=1023 && dot.ry<=767) ir.push_back({(1023.0-dot.rx)/1023.0,dot.ry/767.0});else ir.push_back(nullptr);
        }
        const auto *nc=w->exp.type==EXP_NUNCHUK?&w->exp.nunchuk:w->exp.type==EXP_MOTION_PLUS_NUNCHUK?w->exp.mp.nc:nullptr;
        const bool nc_connected=nc && (w->exp.type==EXP_NUNCHUK || w->exp.mp.ext);
        const bool nc_motion=nc_connected && nc->calibrated && fresh(w->mc_nc_time);
        if(!nc_motion)nc=nullptr;
        constexpr float rad=3.14159265358979323846f/180.f;
        auto bounded=[](float x,float limit){return std::isfinite(x)?std::clamp(x,-limit,limit):0.f;};
        samples.push_back({{"device",ids[i]},{"sequence",w->mc_sequence},{"age_ms",std::min<ULONGLONG>(60000,now>=w->mc_report_time?now-w->mc_report_time:60000)},
          {"buttons",static_cast<unsigned>(w->btns & 0x1f9f)},{"accel_valid",accel},{"gyro_valid",gyro},
          {"accel",{accel?bounded(w->gforce.x,16):0.f,accel?bounded(w->gforce.y,16):0.f,accel?bounded(w->gforce.z,16):1.f}},
          {"gyro",{gyro?bounded(-w->exp.mp.angle_rate_gyro.pitch*rad,40):0.f,gyro?bounded(w->exp.mp.angle_rate_gyro.roll*rad,40):0.f,gyro?bounded(-w->exp.mp.angle_rate_gyro.yaw*rad,40):0.f}},
          {"nunchuk_connected",nc_connected},{"nunchuk_age_ms",std::min<ULONGLONG>(60000,w->mc_nc_time && now>=w->mc_nc_time?now-w->mc_nc_time:60000)},
          {"nunchuk_accel_valid",nc_motion},{"nunchuk_accel",{nc?bounded(nc->gforce.x,16):0.f,nc?bounded(nc->gforce.y,16):0.f,nc?bounded(nc->gforce.z,16):1.f}},
          {"ir",ir},{"stick",{nc?bounded(nc->js.x,1):0.f,nc?bounded(-nc->js.y,1):0.f}},{"nunchuk_buttons",nc?static_cast<unsigned>(nc->btns&3):0u}});
      }
      const char *status=samples.empty()?"Searching for Wii Remotes. Press 1 + 2 to reconnect, or red SYNC for first pairing.":"Wii Remote connected. All four lights mean unassigned; choose a player in the lobby.";
      std::cout<<json{{"samples",samples},{"status",status},{"mouse",mouse_position()}}.dump()<<std::endl;
      emitted=now;
    }
    Sleep(2);
  }
  for(unsigned i=0;i<4;++i)wiiuse_set_leds(wm[i],0);
  wiiuse_cleanup(wm,4);pairing.join();commands.join();ReleaseMutex(exclusive);CloseHandle(exclusive);
}
