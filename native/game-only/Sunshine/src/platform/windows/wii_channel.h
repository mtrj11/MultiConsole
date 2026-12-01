// MultiConsole Wii full-state routing. GPL-3.0-or-later.
// Authentication is supplied by the request's TLS identity, never by JSON.
#pragma once
#include <array>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <map>
#include <mutex>
#include <random>
#include <string>
#include <nlohmann/json.hpp>

namespace multiconsole {
class wii_channel_t {
  using json = nlohmann::json;
  using clock = std::chrono::steady_clock;
  struct device_t { json sample; std::uint64_t sequence = 0; clock::time_point received; unsigned age = 250; };
  struct peer_t { const void *owner = nullptr; std::uint64_t epoch = 0, sequence = 0; std::map<std::string, device_t> devices; std::string ticket; clock::time_point heartbeat {}; };
  struct slot_t { std::string uuid, device; };
  std::mutex mutex;
  std::map<std::string, peer_t> peers;
  std::array<slot_t, 4> slots {};
  std::string session;
  std::uint64_t next_epoch = 1;
  unsigned mask = 0, nunchuk_mask = 0;
  bool room_mode=false;
  std::string phase="playing";
  std::uint64_t revision=1;
  static std::string nonce() { std::random_device r; std::string out; for(unsigned n=0;n<32;++n) out+="0123456789abcdef"[r()&15]; return out; }
  void expire() {
    const auto now=clock::now();
    for(auto &[uuid,p]:peers) if(uuid!="@host" && !p.ticket.empty() && now-p.heartbeat>std::chrono::seconds(12)) {
      p.ticket.clear();p.devices.clear();p.epoch=next_epoch++;p.sequence=0;
      for(auto &s:slots) if(s.uuid==uuid)s={};
      ++revision;
    }
  }
  bool admitted(const std::string &uuid,const peer_t &p) const { return uuid=="@host" || (room_mode?!p.ticket.empty():p.owner!=nullptr); }
  json room_status(const std::string &uuid) {
    auto rows=json::array();
    for(unsigned i=0;i<4;++i) {
      bool ready=false;const auto p=peers.find(slots[i].uuid);
      if(p!=peers.end()&&admitted(slots[i].uuid,p->second)) {
        const auto d=p->second.devices.find(slots[i].device);
        ready=d!=p->second.devices.end()&&clock::now()-d->second.received+std::chrono::milliseconds(d->second.age)<std::chrono::milliseconds(250);
      }
      rows.push_back({{"uuid",slots[i].uuid},{"device",slots[i].device},{"nunchuk",bool(nunchuk_mask&(1u<<i))},{"ready",ready}});
    }
    unsigned count=0;for(const auto &[id,p]:peers) if(id!="@host"&&!p.ticket.empty())++count;
    return {{"v",1},{"session",session},{"revision",revision},{"phase",phase},{"mask",mask},{"you",uuid},{"ticket",uuid=="@host"?"":peers.at(uuid).ticket},{"slots",rows},{"clients",count}};
  }
  static bool hex(const std::string &s) {
    return s.size() >= 16 && s.size() <= 64 && s.find_first_not_of("0123456789abcdef") == std::string::npos;
  }
  static bool vector(const json &v, unsigned count, double limit) {
    if (!v.is_array() || v.size() != count) return false;
    for (const auto &x : v) if (!x.is_number() || !std::isfinite(x.get<double>()) || std::abs(x.get<double>()) > limit) return false;
    return true;
  }
  static bool sample_valid(const json &s) {
    if (!s.is_object() || s.size() != 15 || !hex(s.at("device").get<std::string>()) ||
        !s.at("sequence").is_number_unsigned() || !s.at("age_ms").is_number_unsigned() || s.at("age_ms").get<std::uint64_t>() > 60000 ||
        !s.at("buttons").is_number_unsigned() || (s.at("buttons").get<std::uint64_t>() & ~std::uint64_t(0x1f9f)) ||
        !s.at("accel_valid").is_boolean() || !s.at("gyro_valid").is_boolean() ||
        !vector(s.at("accel"), 3, 16) || !vector(s.at("gyro"), 3, 40) ||
        !s.at("ir").is_array() || s.at("ir").size() != 4) return false;
    for (const auto &p : s.at("ir")) if (!p.is_null() && (!vector(p, 2, 1) || p[0].get<double>() < 0 || p[1].get<double>() < 0)) return false;
    if (!vector(s.at("stick"), 2, 1) || !s.at("nunchuk_buttons").is_number_unsigned() || s.at("nunchuk_buttons").get<unsigned>() > 3) return false;
    if(!s.at("nunchuk_connected").is_boolean() || !s.at("nunchuk_accel_valid").is_boolean() ||
       !s.at("nunchuk_age_ms").is_number_unsigned() || s.at("nunchuk_age_ms").get<std::uint64_t>()>60000 ||
       !vector(s.at("nunchuk_accel"),3,16) || (s.at("nunchuk_accel_valid").get<bool>() && !s.at("nunchuk_connected").get<bool>())) return false;
    return true;
  }
public:
  wii_channel_t(unsigned active, unsigned local, unsigned nunchuk, bool room=false) : mask(active & 15), nunchuk_mask(nunchuk & 15), room_mode(room), phase(room?"waiting":"playing") {
    std::random_device random;
    constexpr char digits[] = "0123456789abcdef";
    for (unsigned i = 0; i < 32; ++i) session += digits[random() & 15];
    peers["@host"].epoch = next_epoch++;
    for (unsigned i = 0; i < 4; ++i) if ((mask & local) & (1u << i)) slots[i].uuid = "@host";
  }
  bool enabled() const { return mask != 0; }
  bool waiting_room() const { return room_mode; }
  void sweep() { std::lock_guard lock(mutex);expire(); }
  bool can_stream(const std::string &uuid) { std::lock_guard lock(mutex);expire();auto it=peers.find(uuid);return !room_mode || (phase=="playing"&&it!=peers.end()&&!it->second.ticket.empty()); }
  json room(const std::string &uuid,const json &body) {
    std::lock_guard lock(mutex);expire();
    try {
      if(!room_mode || uuid.empty() || uuid.size()>64 || !body.is_object())return nullptr;
      const auto action=body.at("action").get<std::string>();
      if(action=="join" && body.size()==1 && uuid!="@host") {
        if(phase=="starting")return nullptr;
        auto found=peers.find(uuid);
        if(found==peers.end() || found->second.ticket.empty()) {
          unsigned count=0;for(const auto &[id,p]:peers)if(!p.ticket.empty())++count;
          if(count>=3)return nullptr;
          for(auto it=peers.begin();it!=peers.end();)if(it->first!="@host"&&!it->second.owner&&it->second.ticket.empty())it=peers.erase(it);else ++it;
          if(peers.size()>=64)return nullptr;
          auto &p=peers[uuid];p.ticket=nonce();p.epoch=next_epoch++;p.sequence=0;p.devices.clear();++revision;
        }
        peers[uuid].heartbeat=clock::now();return room_status(uuid);
      }
      auto it=peers.find(uuid);if(it==peers.end())return nullptr;
      if(uuid!="@host" && (body.value("session","")!=session || it->second.ticket.empty() || body.value("ticket","")!=it->second.ticket))return nullptr;
      const unsigned base=uuid=="@host"?1:3;
      if(action=="poll" && body.size()==base) {it->second.heartbeat=clock::now();return room_status(uuid);}
      if(action=="leave" && body.size()==base && uuid!="@host") {
        it->second.ticket.clear();it->second.devices.clear();it->second.epoch=next_epoch++;it->second.sequence=0;
        for(auto &s:slots)if(s.uuid==uuid)s={};++revision;return json{{"left",true}};
      }
      if(body.at("revision")!=revision)return nullptr;
      if(uuid=="@host" && action=="start" && body.size()==2 && phase=="waiting") {
        bool any=false;for(unsigned i=0;i<4;++i)if(mask&(1u<<i)) {
          if(slots[i].uuid.empty()||slots[i].device.empty())return nullptr;
          const auto &p=peers.at(slots[i].uuid);auto d=p.devices.find(slots[i].device);
          if(!admitted(slots[i].uuid,p)||d==p.devices.end()||clock::now()-d->second.received+std::chrono::milliseconds(d->second.age)>=std::chrono::milliseconds(250))return nullptr;
          any=true;
        }
        if(!any)return nullptr;phase="starting";++revision;return room_status(uuid);
      }
      if(uuid=="@host" && action=="abort" && body.size()==2 && phase=="starting") {phase="waiting";++revision;return room_status(uuid);}
      if(action!="claim" || body.size()!=base+5 || phase=="starting")return nullptr;
      const unsigned player=body.at("player").get<unsigned>();
      const auto device=body.at("device").get<std::string>();const bool nc=body.at("nunchuk").get<bool>();const bool release=body.at("release").get<bool>();
      if(player<1||player>4||!(mask&(1u<<(player-1)))||(!device.empty()&&!hex(device)))return nullptr;
      auto &slot=slots[player-1];
      if(!slot.uuid.empty()&&slot.uuid!=uuid)return nullptr;
      if(!release&&!device.empty()) {
        const auto d=it->second.devices.find(device);
        if(d==it->second.devices.end()||clock::now()-d->second.received+std::chrono::milliseconds(d->second.age)>=std::chrono::milliseconds(250))return nullptr;
        for(unsigned i=0;i<4;++i)if(i!=player-1&&slots[i].uuid==uuid&&slots[i].device==device)return nullptr;
      }
      slot=release?slot_t{}:slot_t{uuid,device};
      if(nc)nunchuk_mask|=1u<<(player-1);else nunchuk_mask&=~(1u<<(player-1));
      it->second.epoch=next_epoch++;it->second.sequence=0;it->second.devices.clear();++revision;
      return room_status(uuid);
    }catch(...){return nullptr;}
  }
  bool starting() {std::lock_guard lock(mutex);return phase=="starting";}
  template<class Publish> bool started(std::uint64_t expected, Publish publish) {std::lock_guard lock(mutex);expire();if(phase!="starting"||revision!=expected||!publish())return false;phase="playing";++revision;return true;}
  unsigned extensions() {std::lock_guard lock(mutex);return nunchuk_mask;}
  int attach(const void *owner, const std::string &uuid) {
    std::lock_guard lock(mutex);
    expire();
    if (uuid.empty() || uuid == "@host" || uuid.size() > 64) return 0;
    if(room_mode) {auto it=peers.find(uuid);if(phase!="playing"||it==peers.end()||it->second.ticket.empty()||it->second.owner)return 0;it->second.owner=owner;return 1;}
    if (peers.contains(uuid) && peers[uuid].owner) return 0;
    unsigned connected = 0;
    for (auto &[id, peer] : peers) if (peer.owner) ++connected;
    if (connected >= 3 || (!peers.contains(uuid) && peers.size() >= 64)) return 0;
    peers[uuid] = {owner, next_epoch++, 0, {}};
    return 1; // Viewer admitted; host explicitly assigns devices, no implicit P2 claim.
  }
  void detach(const void *owner) {
    std::lock_guard lock(mutex);
    for (auto &[id, p] : peers) if (p.owner == owner && id != "@host") {p.owner=nullptr;p.devices.clear();p.sequence=0;p.epoch=next_epoch++;}
  }
  void clear() {
    std::lock_guard lock(mutex);
    for (auto &[id, p] : peers) { p.devices.clear(); p.sequence = 0; p.epoch = next_epoch++; }
  }
  json lease(const std::string &uuid) {
    std::lock_guard lock(mutex);
    expire();
    const auto it = peers.find(uuid);
    if (!enabled() || it == peers.end() || !admitted(uuid,it->second)) return nullptr;
    auto assigned=json::array();
    for(unsigned i=0;i<4;++i) if(slots[i].uuid==uuid && !slots[i].device.empty()) assigned.push_back({{"device",slots[i].device},{"player",i+1},{"nunchuk",true}});
    return {{"v",2},{"session",session},{"epoch",it->second.epoch},{"assignments",assigned}};
  }
  bool update(const std::string &uuid, const json &body) {
    std::lock_guard lock(mutex);
    try {
      expire();
      auto it = peers.find(uuid);
      if (!enabled() || it == peers.end() || !admitted(uuid,it->second) ||
          !body.is_object() || body.size() != 5 || body.at("v") != 2 || body.at("session") != session ||
          body.at("epoch") != it->second.epoch || !body.at("sequence").is_number_unsigned() ||
          !body.at("samples").is_array() || body.at("samples").size() > 4) return false;
      const auto sequence = body.at("sequence").get<std::uint64_t>();
      if (sequence <= it->second.sequence) return false;
      std::map<std::string, device_t> next;
      const auto now = clock::now();
      for (const auto &s : body.at("samples")) {
        if (!sample_valid(s)) return false;
        const auto id = s.at("device").get<std::string>();
        if (next.contains(id)) return false;
        const auto serial = s.at("sequence").get<std::uint64_t>();
        const auto old = it->second.devices.find(id);
        if (old != it->second.devices.end() && serial < old->second.sequence) return false;
        if (old != it->second.devices.end() && serial == old->second.sequence) next[id] = old->second;
        else next[id] = {s, serial, now, s.at("age_ms").get<unsigned>()};
      }
      it->second.devices = std::move(next);
      it->second.sequence = sequence;
      return true;
    } catch (...) { return false; }
  }
  bool configure(const json &values) {
    std::lock_guard lock(mutex);
    try {
      if(room_mode)return false;
      if (!values.is_array() || values.size() != 4) return false;
      std::array<slot_t,4> next;
      for (unsigned i = 0; i < 4; ++i) {
        if (values[i].size() != 2) return false;
        next[i] = {values[i].at("uuid").get<std::string>(),values[i].at("device").get<std::string>()};
        if (next[i].uuid.size() > 64 || (!next[i].device.empty() && !hex(next[i].device)) ||
            (!(mask & (1u<<i)) && (!next[i].uuid.empty() || !next[i].device.empty())) ||
            (next[i].uuid.empty() && !next[i].device.empty())) return false;
        if (!next[i].device.empty()) {
          auto peer = peers.find(next[i].uuid);
          if (peer == peers.end() || !peer->second.devices.contains(next[i].device)) return false;
          for (unsigned j=0;j<i;++j) if (next[j].uuid == next[i].uuid && next[j].device == next[i].device) return false;
        }
      }
      slots = std::move(next);
      // Reject in-flight updates using previous ownership and clear held inputs.
      for (auto &[id,p] : peers) { p.epoch = next_epoch++; p.sequence=0; p.devices.clear(); }
      return true;
    } catch (...) { return false; }
  }
  json status() {
    std::lock_guard lock(mutex);
    expire();
    auto assignments=json::array(), devices=json::array();
    const auto now=clock::now();
    for (const auto &slot:slots) assignments.push_back({{"uuid",slot.uuid},{"device",slot.device}});
    for (const auto &[uuid,p]:peers) for (const auto &[id,d]:p.devices) {
      const auto age=std::chrono::duration_cast<std::chrono::milliseconds>(now-d.received).count()+d.age;
      devices.push_back({{"uuid",uuid},{"device",id},{"fresh",age<250},{"gyro",d.sample.value("gyro_valid",false)},{"nunchuk",d.sample.at("nunchuk_connected")},{"nunchuk_motion",age<250 && d.sample.at("nunchuk_accel_valid").get<bool>() && std::chrono::duration_cast<std::chrono::milliseconds>(now-d.received).count()+d.sample.at("nunchuk_age_ms").get<unsigned>()<250}});
    }
    return {{"slots",assignments},{"devices",devices},{"mask",mask}};
  }
  // 4*64-byte slots; producer age is independent of the pipe heartbeat.
  void encode(unsigned char *output) {
    std::lock_guard lock(mutex);
    expire();
    std::memset(output,0,256);
    const auto now=clock::now();
    for (unsigned port=0;port<4;++port) {
      auto *dst=output+64*port;
      float gravity=1; std::memcpy(dst+16,&gravity,4); std::memcpy(dst+60,&gravity,4); // Neutral upright gravity, never stale swing/free-fall.
      const auto peer=peers.find(slots[port].uuid);
      if (!(mask & (1u<<port)) || peer==peers.end()) continue;
      const auto device=peer->second.devices.find(slots[port].device);
      if (device==peer->second.devices.end()) continue;
      const auto &d=device->second;
      if (std::chrono::duration_cast<std::chrono::milliseconds>(now-d.received).count()+d.age>=250) continue;
      const auto &s=d.sample;
      const unsigned raw=s.at("buttons").get<unsigned>(), nc=s.at("nunchuk_buttons").get<unsigned>();
      std::uint16_t buttons=0;
      const bool nunchuk=true; // Stable NC-capable button layout, regardless of physical attachment.
      const bool nc_connected=nunchuk && s.at("nunchuk_connected").get<bool>();
      const bool nc_fresh=nc_connected && s.at("nunchuk_accel_valid").get<bool>() &&
        std::chrono::duration_cast<std::chrono::milliseconds>(now-d.received).count()+s.at("nunchuk_age_ms").get<unsigned>()<250;
      dst[48]=(nc_connected?1:0)|(nc_fresh?2:0);
      for(unsigned axis=0;axis<3;++axis) {
        const float value=nc_fresh?s.at("nunchuk_accel")[axis].get<float>():(axis==2?1.f:0.f);
        std::memcpy(dst+52+4*axis,&value,4);
      }
      const std::array<unsigned,11> masks={8,4,2,1,16,4096,128,2048,1024,256,512};
      const std::array<unsigned,11> bits=nunchuk ? std::array<unsigned,11>{8,0,3,2,10,11,15,4,5,6,7} : std::array<unsigned,11>{8,0,9,1,2,3,15,4,5,6,7};
      for(unsigned i=0;i<masks.size();++i) if(raw&masks[i]) buttons|=1u<<bits[i];
      if(nc_fresh) { if(nc&1)buttons|=1u<<1; if(nc&2)buttons|=1u<<9; }
      std::memcpy(dst,&buttons,2);
      dst[2]=(s.at("accel_valid").get<bool>()?1:0)|(s.at("gyro_valid").get<bool>()?2:0);
      for(unsigned axis=0;axis<2;++axis) { const std::int16_t value=nc_fresh ? std::lround(s.at("stick")[axis].get<float>()*32767) : 0; std::memcpy(dst+4+2*axis,&value,2); }
      for(unsigned axis=0;axis<3;++axis) {
        const float accel=(dst[2]&1)?s.at("accel")[axis].get<float>():(axis==2?1.0f:0.0f);
        const float gyro=(dst[2]&2)?s.at("gyro")[axis].get<float>():0.0f;
        std::memcpy(dst+8+4*axis,&accel,4); std::memcpy(dst+20+4*axis,&gyro,4);
      }
      for(unsigned i=0;i<4;++i) if(!s.at("ir")[i].is_null()) {
        dst[3]|=1u<<i;
        for(unsigned axis=0;axis<2;++axis) { const std::int16_t value=std::lround(s.at("ir")[i][axis].get<float>()*32767); std::memcpy(dst+32+4*i+2*axis,&value,2); }
      }
    }
  }
};
}
