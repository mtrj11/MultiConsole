/**
 * @file src/platform/windows/game_capture.h
 * @brief Own the exact emulator process and window for MultiConsole capture.
 */
#pragma once
#include <Windows.h>
#include <atomic>
#include <cstdlib>
#include <limits>
#include <memory>
#include <mutex>
#include <string>

namespace multiconsole {
  /** @brief Lifetime-bound game target; an invalid target never becomes a desktop capture. */
  struct game_target_t {
    HANDLE process = nullptr;  ///< Retained process identity, not just a reusable PID.
    DWORD pid = 0;  ///< Emulator child process selected by the Rust launcher.
    HWND window = nullptr;  ///< Original visible emulator window.
    std::atomic_bool failed {false};  ///< Permanent failure latch for this hosting session.

    /** @brief Find a single visible, unowned top-level window belonging to the emulator. */
    static BOOL CALLBACK enumerate(HWND candidate, LPARAM context) {
      auto self = reinterpret_cast<game_target_t *>(context);
      DWORD owner = 0;
      GetWindowThreadProcessId(candidate, &owner);
      if (owner == self->pid && IsWindowVisible(candidate) && !GetWindow(candidate, GW_OWNER)) {
        RECT rect {};
        if (GetClientRect(candidate, &rect) && rect.right > 160 && rect.bottom > 120) {
          if (self->window) {
            self->failed = true;  // Ambiguous windows must not silently select another surface.
            return FALSE;
          }
          self->window = candidate;
        }
      }
      return TRUE;
    }

    /** @brief Resolve the launcher-owned emulator once, retaining its process handle. */
    game_target_t() : game_target_t(std::getenv("MULTICONSOLE_GAME_PID"),std::getenv("MULTICONSOLE_GAME_CREATED")) {}
    game_target_t(const char *value,const char *created) {
      if (!value || !*value) {
        failed = true;
        return;
      }
      char *end = nullptr;
      for (const char *p = value; *p; ++p) {
        if (*p < '0' || *p > '9') { failed = true; return; }
      }
      auto parsed = std::strtoull(value, &end, 10);
      if (*end || parsed == 0 || parsed > std::numeric_limits<DWORD>::max()) {
        failed = true;
        return;
      }
      pid = static_cast<DWORD>(parsed);
      process = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
      if (!process) {
        failed = true;
        return;
      }

      FILETIME creation {}, exit {}, kernel {}, user {};
      if (!created || !*created || !GetProcessTimes(process, &creation, &exit, &kernel, &user)) {
        failed = true;
        return;
      }
      for (const char *p = created; *p; ++p) {
        if (*p < '0' || *p > '9') { failed = true; return; }
      }
      auto expected = std::strtoull(created, &end, 10);
      const auto actual = (static_cast<unsigned long long>(creation.dwHighDateTime) << 32) | creation.dwLowDateTime;
      if (*end || expected != actual) { failed = true; return; }
      for (int attempt = 0; attempt < 100 && !window && !failed; ++attempt) {
        if (WaitForSingleObject(process, 0) != WAIT_TIMEOUT) {
          failed = true;
          break;
        }
        EnumWindows(enumerate, reinterpret_cast<LPARAM>(this));
        if (!window) {
          Sleep(100);
        }
      }
      if (!window) {
        failed = true;
      }
    }

    /** @brief Release the process identity after the streaming host exits. */
    ~game_target_t() {
      if (process) {
        CloseHandle(process);
      }
    }

    /** @brief Check process/window identity independently of the host preview's visibility. */
    bool valid() {
      DWORD owner = 0;
      GetWindowThreadProcessId(window, &owner);
      if (!process || failed || WaitForSingleObject(process, 0) != WAIT_TIMEOUT ||
          !IsWindow(window) || owner != pid) {
        failed = true;
        return false;
      }
      return true;
    }
  };

  inline bool lobby_mode() { return std::getenv("MULTICONSOLE_LOBBY")!=nullptr; }
  struct target_holder_t {
    game_target_t initial;
    std::unique_ptr<game_target_t> bound;
    std::atomic<game_target_t*> published {&initial};
    std::mutex mutex;
  };
  inline target_holder_t &target_holder(){static target_holder_t h;return h;}
  inline game_target_t &game_target(){return *target_holder().published.load();}
  inline bool game_ready(){auto &h=target_holder();return !lobby_mode() || h.published.load()!=&h.initial;}
  inline bool bind_game(std::unique_ptr<game_target_t> next) {
    auto &h=target_holder();std::lock_guard lock(h.mutex);
    if(!lobby_mode()||h.published.load()!=&h.initial)return false;
    if(!next->valid())return false;
    h.bound=std::move(next);h.published.store(h.bound.get());return true;
  }
}
