// Hardware-free regressions against the production WiiUse decoder.
#include "wiiuse/nunchuk.h"
#include "wiiuse/motion_plus.h"
extern "C" {
#include "wiiuse/events.h"
}
#include <cassert>
#include <cmath>
#include <cstring>
#include <cstdlib>
#include <iostream>
static bool close(float a,float b){return std::fabs(a-b)<0.001f;}
int main(){
  wiimote_t w{};
  byte calibration[16]={128,128,128,0,155,155,155,0,230,30,128,230,30,128};
  auto &nc=w.exp.nunchuk;
  assert(nunchuk_calibrate(&w,&nc,calibration,16));
  byte raw[6]={128,128,128,128,155,3};
  nunchuk_event(&nc,raw); assert(close(nc.gforce.x,0)&&close(nc.gforce.z,1));
  raw[2]=182;nunchuk_event(&nc,raw);assert(close(nc.gforce.x,2)&&close(nc.gforce.z,1));
  calibration[4]=127;assert(!nunchuk_calibrate(&w,&nc,calibration,16));
  calibration[4]=128;assert(!nunchuk_calibrate(&w,&nc,calibration,16));
  calibration[4]=155;assert(!nunchuk_calibrate(&w,&nc,calibration,13));
  assert(nunchuk_calibrate(&w,&nc,calibration,16));
  w.exp.type=EXP_NUNCHUK;
  byte event[21]{};memcpy(event+2,raw,6);
  for(byte buttons=0;buttons<4;++buttons){
    event[7]=buttons;w.mc_nc_time=0;w.mc_gyro_time=0;
    propagate_event(&w,WM_RPT_BTN_EXP,event);
    assert(w.mc_nc_time && !w.mc_gyro_time && nc.btns==((~buttons)&3));
  }
  // MotionPlus moves the Z MSB's low bit and both button bits.
  w.exp.type=EXP_MOTION_PLUS_NUNCHUK;w.exp.mp.nc=&nc;w.exp.mp.ext=1;
  for(unsigned z=128;z<183;++z)for(unsigned buttons=0;buttons<4;++buttons){
    byte mp[6]={128,128,155,128,static_cast<byte>((z&0xfe)|1),
      static_cast<byte>(((z&1)<<7)|(buttons<<2))};
    motion_plus_event(&w.exp.mp,w.exp.type,mp);
    assert(close(nc.gforce.x,1));assert(close(nc.gforce.z,(z-128)/27.f));assert(nc.btns==((~buttons)&3));
  }
  // Read replies cannot underflow or overflow the 16-byte calibration buffer.
  byte guarded[18];memset(guarded,0xa5,18);
  auto *req=static_cast<read_req_t*>(calloc(1,sizeof(read_req_t)));
  req->addr=0x04a40040;req->size=req->wait=16;req->buf=guarded+1;w.read_req=req;
  byte reply[21]{};reply[2]=0xf0;reply[4]=0x30;
  propagate_event(&w,WM_RPT_READ,reply);assert(req->wait==16 && guarded[0]==0xa5);
  reply[4]=0x48;propagate_event(&w,WM_RPT_READ,reply);assert(req->wait==16 && guarded[17]==0xa5);
  reply[4]=0x40;memcpy(reply+5,calibration,16);propagate_event(&w,WM_RPT_READ,reply);
  assert(req->wait==0 && guarded[0]==0xa5 && guarded[17]==0xa5 && !memcmp(guarded+1,calibration,16));
  free(req);w.read_req=nullptr;
  // Timed-out reads are cancelled without leaving their buffers queued.
  nc.calibrated=0;w.mc_nc_pending=1;w.mc_nc_retry=GetTickCount64()-3000;w.mc_nc_attempts=3;
  req=static_cast<read_req_t*>(calloc(1,sizeof(read_req_t)));req->buf=w.mc_nc_calibration;w.read_req=req;
  memset(event,0,sizeof(event));event[6]=1;event[7]=2;
  propagate_event(&w,WM_RPT_BTN_EXP,event);assert(!w.mc_nc_pending && !w.read_req);
  // Detaching invalidates calibration and both held extension buttons.
  nc.calibrated=1;nc.btns=3;w.mc_nc_time=GetTickCount64();event[6]=0;
  propagate_event(&w,WM_RPT_BTN_EXP,event);assert(!nc.calibrated && !nc.btns && !w.mc_nc_time);
  std::cout<<"PASS: 0/1/2g calibration, invalid calibration, C/Z freshness, MotionPlus Z/button inverse, read bounds, timeout and detach\n";
}
