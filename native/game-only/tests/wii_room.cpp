// Production room state: competing clients, multiple controllers and live reconnect.
#define main channel_regression_main
#include "wii_channel.cpp"
#undef main
#include <thread>
#include <atomic>
json request(json room,std::string action) {
  json out={{"action",action}};
  if(room["you"]!="@host") {out["session"]=room["session"];out["ticket"]=room["ticket"];}
  return out;
}
json claim(json room,unsigned player,std::string device="",bool release=false) {
  auto out=request(room,"claim");out["revision"]=room["revision"];out["player"]=player;
  out["device"]=device;out["nunchuk"]=false;out["release"]=release;return out;
}
int main() {
  multiconsole::wii_channel_t room(15,1,0,true);
  auto host=room.room("@host",{{"action","poll"}});
  auto a=room.room("alice",{{"action","join"}}),b=room.room("bob",{{"action","join"}}),c=room.room("chris",{{"action","join"}});
  assert(!a.is_null()&&!b.is_null()&&!c.is_null());
  assert(room.room("fourth",{{"action","join"}}).is_null());
  assert(!room.can_stream("alice"));int owner;assert(!room.attach(&owner,"alice"));
  a=room.room("alice",request(a,"poll"));b=room.room("bob",request(b,"poll"));
  // Two requests based on one revision cannot both win a free slot.
  std::atomic<unsigned> winners=0;
  std::thread t1([&]{if(!room.room("alice",claim(a,2)).is_null())++winners;});
  std::thread t2([&]{if(!room.room("bob",claim(b,2)).is_null())++winners;});t1.join();t2.join();assert(winners==1);
  a=room.room("alice",request(a,"poll"));b=room.room("bob",request(b,"poll"));
  auto winner=a["slots"][1]["uuid"].get<std::string>();auto won=winner=="alice"?a:b;
  assert(room.room(winner=="alice"?"bob":"alice",claim(winner=="alice"?b:a,2)).is_null());
  assert(!room.room(winner,claim(won,2,"",true)).is_null());
  // Host P1; two remotes on Alice's PC; Bob P4. No NC commitment.
  const std::string h(64,'1'),a1(64,'2'),a2(64,'3'),b1(64,'4');
  auto assign=[&](std::string uuid,json who,unsigned player,std::string id,json samples){
    assert(room.update(uuid,frame(room.lease(uuid),1,samples)));
    who=room.room(uuid,request(who,"poll"));auto next=room.room(uuid,claim(who,player,id));assert(!next.is_null());return next;
  };
  host=assign("@host",host,1,h,{sample(h)});
  a=assign("alice",a,2,a1,{sample(a1),sample(a2)});
  a=assign("alice",a,3,a2,{sample(a1),sample(a2)});
  b=assign("bob",b,4,b1,{sample(b1)});
  assert(room.lease("alice")["assignments"].size()==2);
  a=room.room("alice",request(a,"poll"));assert(room.room("alice",claim(a,3,a1)).is_null());
  auto refresh=[&]{assert(room.update("@host",frame(room.lease("@host"),1,{sample(h)})));assert(room.update("alice",frame(room.lease("alice"),1,{sample(a1),sample(a2)})));assert(room.update("bob",frame(room.lease("bob"),1,{sample(b1)})));};refresh();
  host=room.room("@host",request(host,"poll"));auto start=request(host,"start");start["revision"]=host["revision"];host=room.room("@host",start);assert(host["phase"]=="starting");
  // A stale bind cannot publish after a member leaves.
  const auto before=host["revision"].get<uint64_t>();bool published=false;
  assert(!room.room("chris",request(c,"leave")).is_null());
  assert(!room.started(before,[&]{published=true;return true;}));assert(!published);
  host=room.room("@host",request(host,"poll"));auto abort=request(host,"abort");abort["revision"]=host["revision"];host=room.room("@host",abort);
  start=request(host,"start");start["revision"]=host["revision"];host=room.room("@host",start);assert(host["phase"]=="starting");
  auto lease=room.lease("alice");assert(room.started(host["revision"],[&]{return true;}));
  assert(room.can_stream("alice")&&room.attach(&owner,"alice"));assert(room.lease("alice")==lease);
  // Attachment changes preserve assignment/epoch and the Remote button layout.
  auto sample_a=sample(a1,2);sample_a["buttons"]=0x1012u;sample_a["nunchuk_connected"]=false;sample_a["nunchuk_accel_valid"]=false;
  assert(room.update("alice",frame(lease,2,{sample_a,sample(a2,2)})));unsigned char off[256],on[256];room.encode(off);
  sample_a["sequence"]=3u;sample_a["nunchuk_connected"]=true;sample_a["nunchuk_accel_valid"]=true;sample_a["nunchuk_buttons"]=0u;
  assert(room.update("alice",frame(lease,3,{sample_a,sample(a2,3)})));room.encode(on);
  assert(off[64]==on[64]&&off[65]==on[65]&&off[112]==0&&on[112]==3);assert(room.lease("alice")==lease);
  room.detach(&owner);assert(!room.lease("alice").is_null());assert(room.lease("alice")["assignments"].size()==2);
  auto stale=a;std::this_thread::sleep_for(std::chrono::milliseconds(12100));room.sweep();assert(room.lease("alice").is_null());
  a=room.room("alice",{{"action","join"}});assert(a["phase"]=="playing");assert(a["ticket"]!=stale["ticket"]);
  assert(room.room("alice",request(stale,"leave")).is_null());
  assert(room.update("alice",frame(room.lease("alice"),1,{sample(a1)})));
  assert(!room.room("alice",claim(a,2,a1)).is_null());
  assert(room.lease("alice")["assignments"][0]["player"]==2);
  std::cout<<"PASS: three clients, competing claims, host P1 + guest P2/P3, sealed start, bind race, live attachments, expiry and gameplay reclaim\n";
}
