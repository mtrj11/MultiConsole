#include "../Sunshine/src/platform/windows/wii_channel.h"
#include <cassert>
#include <iostream>
using json=nlohmann::json;
json sample(std::string device,unsigned serial=1,unsigned age=0) {
  return {{"device",device},{"sequence",serial},{"age_ms",age},{"buttons",8u},{"accel_valid",true},{"gyro_valid",true},
    {"accel",{0.,0.,1.}},{"gyro",{1.,2.,3.}},{"ir",json::array({json::array({.25,.75}),nullptr,nullptr,nullptr})},{"stick",{.5,-.5}},{"nunchuk_buttons",1u},{"nunchuk_connected",true},{"nunchuk_age_ms",0u},{"nunchuk_accel_valid",true},{"nunchuk_accel",{2.,3.,4.}}};
}
json frame(const json &lease,unsigned seq,json samples) {return {{"v",2},{"session",lease["session"]},{"epoch",lease["epoch"]},{"sequence",seq},{"samples",samples}};}
int main() {
  // Exact requested arrangement: host P1, friend P2, distinct motions and LEDs.
  {
    multiconsole::wii_channel_t pair(3,1,2); int connection;
    const auto host_id=std::string(64,'1'),guest_id=std::string(64,'2');
    assert(pair.attach(&connection,"guest"));
    auto hl=pair.lease("@host"),gl=pair.lease("guest");
    assert(pair.update("@host",frame(hl,1,{sample(host_id)})));
    assert(pair.update("guest",frame(gl,1,{sample(guest_id)})));
    assert(pair.configure(json::array({json{{"uuid","@host"},{"device",host_id}},json{{"uuid","guest"},{"device",guest_id}},json{{"uuid",""},{"device",""}},json{{"uuid",""},{"device",""}}})));
    hl=pair.lease("@host");gl=pair.lease("guest");
    assert(hl["assignments"][0]["player"]==1 && gl["assignments"][0]["player"]==2);
    assert(gl["assignments"][0]["nunchuk"]==true);
    auto hs=sample(host_id,2),gs=sample(guest_id,2);hs["buttons"]=4u;hs["nunchuk_connected"]=false;hs["nunchuk_accel_valid"]=false;gs["accel"][0]=5.;gs["nunchuk_accel"][0]=7.;
    assert(pair.update("@host",frame(hl,1,{hs})));assert(pair.update("guest",frame(gl,1,{gs})));
    unsigned char bytes[256];pair.encode(bytes);float h,g,n;
    memcpy(&h,bytes+8,4);memcpy(&g,bytes+64+8,4);memcpy(&n,bytes+64+52,4);
    assert(h==0 && g==5 && n==7 && bytes[0]==1 && bytes[65]==1);
  }
  multiconsole::wii_channel_t channel(15,3,8);
  const auto a=std::string(64,'a'),b=std::string(64,'b'),c=std::string(64,'c'),d=std::string(64,'d');
  int owner1,owner2;
  assert(channel.attach(&owner1,"friend")==1);
  assert(channel.attach(&owner2,"friend")==0);
  auto host=channel.lease("@host"),guest=channel.lease("friend");
  assert(channel.update("@host",frame(host,1,{sample(a),sample(b)})));
  assert(channel.update("friend",frame(guest,1,{sample(c),sample(d)})));
  assert(!channel.update("unknown",frame(guest,2,{sample(c)})));
  assert(!channel.update("friend",frame(host,2,{sample(c)})));
  auto slots=json::array({json{{"uuid","@host"},{"device",a}},json{{"uuid","@host"},{"device",b}},json{{"uuid","friend"},{"device",c}},json{{"uuid","friend"},{"device",d}}});
  auto duplicate=slots; duplicate[3]=slots[2]; assert(!channel.configure(duplicate));
  assert(channel.configure(slots));
  assert(!channel.update("friend",frame(guest,2,{sample(c)}))); // Reassignment invalidated the old lease.
  host=channel.lease("@host");guest=channel.lease("friend");
  assert(channel.update("@host",frame(host,1,{sample(a,2),sample(b,2)})));
  assert(channel.update("friend",frame(guest,1,{sample(c,2),sample(d,2)})));
  unsigned char output[256];channel.encode(output);
  for(unsigned i=0;i<4;++i) {uint16_t buttons;memcpy(&buttons,output+64*i,2);assert(buttons&(1<<8));assert(output[64*i+3]==1);float gyro;memcpy(&gyro,output+64*i+20,4);assert(gyro==1);}
  assert(channel.lease("friend")["assignments"].size()==2);
  auto bad=sample(c,3);bad["gyro"][1]=100.;assert(!channel.update("friend",frame(guest,2,{bad})));
  assert(!channel.update("friend",frame(guest,1,{sample(c,3)}))); // Replay.
  assert(channel.update("friend",frame(guest,2,{sample(c,3,251),sample(d,3,251)})));
  channel.encode(output);for(unsigned i=2;i<4;++i){assert(output[64*i]==0 && output[64*i+1]==0 && output[64*i+3]==0);float v;memcpy(&v,output+64*i+20,4);assert(v==0);}
  // A current Remote sample must not refresh the independently aged Nunchuk.
  auto stale_nc=sample(d,4);stale_nc["nunchuk_age_ms"]=251u;
  assert(channel.update("friend",frame(guest,3,{stale_nc})));
  channel.encode(output);uint16_t held;memcpy(&held,output+192,2);assert(held==(1u<<8));
  float nc_z,remote_z;memcpy(&nc_z,output+192+60,4);memcpy(&remote_z,output+192+16,4);assert(nc_z==1 && remote_z==1 && output[192+48]==1);
  auto disconnected=sample(d,5);disconnected["nunchuk_connected"]=false;disconnected["nunchuk_accel_valid"]=false;
  assert(channel.update("friend",frame(guest,4,{disconnected})));channel.encode(output);assert(output[192+48]==0);
  auto wrong_version=frame(guest,5,{sample(d,6)});wrong_version["v"]=1;assert(!channel.update("friend",wrong_version));
  auto bad_nc=sample(d,6);bad_nc["nunchuk_accel"][0]=17.;assert(!channel.update("friend",frame(guest,5,{bad_nc})));
  channel.detach(&owner1);assert(channel.lease("friend").is_null());assert(!channel.update("friend",frame(guest,3,{sample(c,4)})));
  assert(channel.attach(&owner2,"friend")==1);assert(channel.lease("friend")["epoch"]!=guest["epoch"]);
  channel.detach(&owner1);assert(!channel.lease("friend").is_null()); // Late old disconnect cannot drop the replacement.
  std::cout<<"PASS: mixed 2+2 sources, four slots, replay/epoch/auth isolation, duplicate rejection, raw IR/gyro, stale release and reconnect ownership\n";
  return 0;
}
