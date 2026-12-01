/**
 * @file src/platform/windows/game_input.h
 * @brief Send three independent guest pads to RetroArch without desktop input.
 */
#pragma once
#include "game_capture.h"
#include <array>
#include <cstring>
#include <cstdio>
#include <mutex>
#include <string>
#include <thread>
#include <map>
#include <nlohmann/json.hpp>
#include "wii_channel.h"

namespace multiconsole {
  /** @brief Bounded full-state pipe writer owned by the streaming process. */
  class game_input_t {
    std::mutex mutex;  ///< Protect the latest state, without queueing events.
    struct slot_t {
      const void *owner = nullptr;  ///< Retained paired-client input context.
      std::string client;  ///< Authenticated paired-client UUID, retained across reconnects.
      int controller = -1;  ///< -1 for keyboard, otherwise guest gamepad index 0–3.
      std::array<bool, 24> held {};  ///< This guest's buttons and stick directions.
      std::uint16_t buttons = 0;  ///< Controller button snapshot.
      std::array<std::int16_t, 4> axes {};  ///< Controller stick snapshot.
    };
    std::array<slot_t, 3> slots {};  ///< Player 2, 3, and 4; Player 1 remains local.
    unsigned capacity = 0;  ///< Number of enabled guest slots, bounded by game metadata.
    std::map<std::string, std::array<unsigned, 24>> keymaps;  ///< Layouts keyed by authenticated paired identity.
    std::jthread worker;  ///< Asynchronous heartbeat writer; never blocks the input thread.
    static unsigned env_mask(const char *name) {
      const char *value=std::getenv(name);
      return value ? std::strtoul(value,nullptr,10)&15 : 0;
    }
  public:
    wii_channel_t wii {env_mask("MULTICONSOLE_WII_MASK"),env_mask("MULTICONSOLE_WII_LOCAL_MASK"),env_mask("MULTICONSOLE_WII_NUNCHUK_MASK"),lobby_mode()};
    /** @brief Start the dedicated local pipe writer. */
    game_input_t() {
      const char *limit = std::getenv("MULTICONSOLE_PLAYER_LIMIT");
      if (limit && std::strlen(limit) == 1 && *limit >= '2' && *limit <= '4') capacity = *limit - '1';
      const char *devices = std::getenv("MULTICONSOLE_GUEST_DEVICES");
      int a = -1, b = -1, c = -1;
      if (devices && std::sscanf(devices, "%d,%d,%d", &a, &b, &c) == 3 &&
          a >= -1 && a <= 3 && b >= -1 && b <= 3 && c >= -1 && c <= 3) {
        slots[0].controller = a; slots[1].controller = b; slots[2].controller = c;
      }
      worker = std::jthread([this](std::stop_token stop) { run(stop); });
    }
    /** @brief Stop and join before shared state is destroyed. */
    ~game_input_t() { worker.request_stop(); worker.join(); }
    /** @brief Accept raw physical virtual-key codes only into the sending guest's pad. */
    void key(const void *owner, unsigned key, bool release) {
      if (!key) return;
      static constexpr std::array<unsigned, 24> defaults = {0x58,0x5a,0x53,0x41,0xa1,0x0d,0x26,0x28,0x25,0x27,0x51,0x57,0x45,0x52,0x54,0x59,0x4a,0x4c,0x49,0x4b,0x34,0x36,0x38,0x35};
      std::lock_guard lock(mutex);
      for (auto &slot : slots) if (slot.owner == owner && slot.controller == -1) {
        const auto layout = keymaps.find(slot.client);
        const auto &keys = layout == keymaps.end() ? defaults : layout->second;
        for (unsigned i = 0; i < 24; ++i) if (keys[i] == key) slot.held[i] = !release;
      }
    }
    /** @brief Change only the authenticated caller's keyboard, clearing held state atomically. */
    bool keyboard(const std::string &client, const nlohmann::json &values) {
      if (client.empty() || !values.is_array() || values.size() != 24) return false;
      std::array<unsigned, 24> keys {};
      for (unsigned i = 0; i < 24; ++i) {
        if (!values[i].is_number_unsigned()) return false;
        const auto raw = values[i].get<uint64_t>();
        if (!(raw == 0 || raw == 8 || raw == 9 || raw == 13 || raw == 32 || raw == 0xa1 ||
            (raw >= 0x25 && raw <= 0x28) || (raw >= 0x30 && raw <= 0x39) || (raw >= 0x41 && raw <= 0x5a))) return false;
        keys[i] = static_cast<unsigned>(raw);
        for (unsigned j = 0; j < i; ++j) if (raw && keys[j] == raw) return false;
      }
      std::lock_guard lock(mutex);
      if (!keymaps.contains(client) && keymaps.size() >= 64) return false;
      keymaps[client] = keys;
      for (auto &slot : slots) if (slot.client == client) slot.held.fill(false);
      return true;
    }
    /** @brief Reserve a stable slot when a paired client starts or resumes its stream. */
    int attach(const void *owner, const std::string &client) {
      if (wii.enabled()) return wii.attach(owner,client);
      std::lock_guard lock(mutex);
      if (client.empty()) return 0;
      for (unsigned i = 0; i < capacity; ++i) if (slots[i].client == client) {
        if (slots[i].owner) return 0; // Duplicate live connections cannot share a pad.
        slots[i].owner = owner;
        return i + 2;
      }
      for (unsigned i = 0; i < capacity; ++i) if (slots[i].client.empty()) {
        slots[i].owner = owner;
        slots[i].client = client;
        slots[i].held.fill(false);
        return i + 2;
      }
      return 0;
    }
    /** @brief Release only the disconnecting guest's controls while reserving its slot. */
    void clear(const void *owner) {
      if (wii.enabled()) { wii.detach(owner); return; }
      std::lock_guard lock(mutex);
      for (auto &slot : slots) if (slot.owner == owner) {
        slot.held.fill(false); slot.buttons = 0; slot.axes.fill(0); slot.owner = nullptr;
      }
    }
    /** @brief Forget a guest whose retained streaming session has ended. */
    void release(const void *owner) {
      if (wii.enabled()) { wii.detach(owner); return; }
      std::lock_guard lock(mutex);
      for (auto &slot : slots) if (slot.owner == owner) slot = {};
    }
    /** @brief Clear all held states on transport failure, keeping client assignments. */
    void clear_all() {
      if (wii.enabled()) { wii.clear(); return; }
      std::lock_guard lock(mutex);
      for (auto &slot : slots) { slot.held.fill(false); slot.buttons = 0; slot.axes.fill(0); }
    }
    /** @brief Read player assignments for the authenticated launcher's lobby. */
    nlohmann::json status() {
      std::lock_guard lock(mutex);
      auto players = nlohmann::json::array();
      for (unsigned i = 0; i < 3; ++i)
        players.push_back({{"player", i+2}, {"enabled", i < capacity}, {"uuid", slots[i].client},
          {"connected", slots[i].owner != nullptr}, {"controller", slots[i].controller}});
      return {{"status", true}, {"players", players}, {"capture_alive", game_target().valid()}, {"wii",wii.enabled()?wii.status():nlohmann::json(nullptr)}};
    }
    /** @brief Atomically rearrange assigned clients and devices without merging players. */
    bool configure(const nlohmann::json &players) {
      if (!players.is_array() || players.size() != 3) return false;
      std::lock_guard lock(mutex);
      std::array<slot_t, 3> next {};
      for (unsigned i = 0; i < 3; ++i) {
        const auto client = players.at(i).at("uuid").get<std::string>();
        const auto controller = players.at(i).at("controller").get<int>();
        if (client.size() > 64 || controller < -1 || controller > 3 || (i >= capacity && !client.empty())) return false;
        for (unsigned j = 0; j < i; ++j) if (!client.empty() && next[j].client == client) return false;
        next[i].client = client;
        next[i].controller = controller;
        for (const auto &previous : slots) if (!client.empty() && previous.client == client) next[i].owner = previous.owner;
      }
      // Moving a connected player is supported; removing it requires disconnect first.
      for (const auto &previous : slots) if (previous.owner) {
        bool retained = false;
        for (const auto &slot : next) retained |= slot.client == previous.client;
        if (!retained) return false;
      }
      slots = std::move(next);
      return true;
    }
    /** @brief Map one chosen Moonlight controller directly to its guest's RetroPad. */
    void pad(const void *owner, int index, unsigned flags, unsigned left_trigger, unsigned right_trigger,
             std::int16_t lx, std::int16_t ly, std::int16_t rx, std::int16_t ry) {
      std::lock_guard lock(mutex);
      // Moonlight uses XInput button masks; RetroPad uses Nintendo-style positions.
      static constexpr unsigned masks[] = {0x2000,0x8000,0x20,0x10,1,2,4,8,0x1000,0x4000,0x100,0x200,0,0,0x40,0x80};
      for (auto &slot : slots) if (slot.owner == owner && slot.controller == index) {
        slot.buttons = 0;
        for (unsigned i = 0; i < 16; ++i) if (flags & masks[i]) slot.buttons |= 1 << i;
        if (left_trigger > 30) slot.buttons |= 1 << 12;
        if (right_trigger > 30) slot.buttons |= 1 << 13;
        slot.axes = {lx, static_cast<std::int16_t>(ly == -32768 ? 32767 : -ly), rx, static_cast<std::int16_t>(ry == -32768 ? 32767 : -ry)};
      }
    }
  private:
    /** @brief Encode and send full state every 20 ms until game or host stops. */
    void run(std::stop_token stop) {
      const char *token = std::getenv("MULTICONSOLE_GAME_INPUT_PIPE");
      if (!token || std::strlen(token) != 64) return;
      const bool is_wii=wii.enabled();
      std::vector<unsigned char> packet(is_wii?304:80,0);
      std::memcpy(packet.data(), is_wii?"MCWI\2\4\0\0":"MCGP\2\3\0\0", 8);
      for (unsigned i = 0; i < 64; ++i) {
        unsigned value = token[i];
        if (!((value >= '0' && value <= '9') || (value >= 'a' && value <= 'f'))) return;
        value = value <= '9' ? value - '0' : value - 'a' + 10;
        packet[(is_wii?272:48) + i/2] |= value << (i % 2 ? 0 : 4);
      }
      std::string name = "\\\\.\\pipe\\MultiConsoleGame-" + std::string(token);
      HANDLE pipe = INVALID_HANDLE_VALUE;
      OVERLAPPED overlapped {};
      overlapped.hEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
      if (!overlapped.hEvent) return;
      std::uint32_t sequence = 0;
      while (!stop.stop_requested()) {
        wii.sweep();
        if(!game_ready()){std::this_thread::sleep_for(std::chrono::milliseconds(20));continue;}
        if(!game_target().valid())break;
        if (pipe == INVALID_HANDLE_VALUE) {
          pipe = CreateFileA(name.c_str(), GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, nullptr);
        }
        if (pipe != INVALID_HANDLE_VALUE) {
          static constexpr unsigned bits[] = {8,0,9,1,2,3,4,5,6,7,10,11,12,13,14,15};
          if (is_wii) {
            const std::uint32_t mask=env_mask("MULTICONSOLE_WII_MASK");
            std::memcpy(packet.data()+12,&mask,4);
            wii.encode(packet.data()+16);
          } else {
            std::lock_guard lock(mutex);
            for (unsigned player = 0; player < slots.size(); ++player) {
              const auto &held = slots[player].held;
              std::uint16_t buttons = 0;
              std::int16_t axes[4] {};
              for (unsigned i = 0; i < 16; ++i) if (held[i]) buttons |= 1 << bits[i];
              for (unsigned i = 0; i < 4; ++i) axes[i] = (int(held[17 + 2*i]) - int(held[16 + 2*i])) * 32767;
              if (slots[player].controller >= 0) {
                buttons = slots[player].buttons;
                std::copy(slots[player].axes.begin(), slots[player].axes.end(), axes);
              }
              std::memcpy(packet.data() + 12 + player * 10, &buttons, 2);
              std::memcpy(packet.data() + 14 + player * 10, axes, 8);
            }
          }
          ++sequence;
          std::memcpy(packet.data() + 8, &sequence, 4);
          DWORD bytes = 0;
          ResetEvent(overlapped.hEvent);
          bool ok = WriteFile(pipe, packet.data(), packet.size(), &bytes, &overlapped);
          if (!ok && GetLastError() == ERROR_IO_PENDING) {
            if (WaitForSingleObject(overlapped.hEvent, 20) != WAIT_OBJECT_0) CancelIoEx(pipe, &overlapped);
            // Complete cancellation before the OVERLAPPED or packet buffer is reused.
            ok = GetOverlappedResult(pipe, &overlapped, &bytes, TRUE);
          }
          if (!ok || bytes != packet.size()) { CloseHandle(pipe); pipe = INVALID_HANDLE_VALUE; clear_all(); }
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
      }
      // RetroArch releases state on broken pipe or missing valid heartbeat.
      if (pipe != INVALID_HANDLE_VALUE) CloseHandle(pipe);
      CloseHandle(overlapped.hEvent);
    }
  };
  /** @brief Return the three-guest channel; target outlives the writer at shutdown. */
  inline game_input_t &game_input() { game_target(); static game_input_t input; return input; }
}
