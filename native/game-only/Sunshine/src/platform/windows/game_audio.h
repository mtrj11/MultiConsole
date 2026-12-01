/**
 * @file src/platform/windows/game_audio.h
 * @brief Process-only WASAPI activation; never captures a desktop endpoint.
 */
#pragma once
#include <audioclient.h>
#include <mmdeviceapi.h>
#include <atomic>

namespace multiconsole {
  /**
   * @brief Windows SDK process-loopback ABI, absent from MinGW's headers.
   * @see https://learn.microsoft.com/windows/win32/api/audioclientactivationparams/ns-audioclientactivationparams-audioclient_activation_params
   */
  struct process_audio_parameters_t {
    DWORD activation_type = 1;  ///< AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK.
    DWORD process_id = 0;  ///< TargetProcessId.
    DWORD loopback_mode = 0;  ///< INCLUDE_TARGET_PROCESS_TREE.
  };
  static_assert(sizeof(process_audio_parameters_t) == 12);
  /** @brief Heap-owned activation state that survives a timed-out caller. */
  class audio_activation_t final: public IActivateAudioInterfaceCompletionHandler, public IAgileObject {
  public:
    std::atomic<ULONG> references {1};  ///< Caller and Windows callback ownership.
    HANDLE event = CreateEventW(nullptr, TRUE, FALSE, nullptr);  ///< Completion signal.
    process_audio_parameters_t parameters {};  ///< Backing storage for the activation blob.
    PROPVARIANT property {};  ///< Blob remains valid until asynchronous completion.
    HRESULT result = E_PENDING;  ///< Activation or interface-query result.
    IAudioClient *client = nullptr;  ///< Owned capture interface.

    /** @brief Release resources after both Windows and the caller release ownership. */
    ~audio_activation_t() {
      if (client) client->Release();
      if (event) CloseHandle(event);
    }
    /** @brief Advertise the callback and free-threaded identity. */
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void **out) override {
      if (!out) return E_POINTER;
      *out = nullptr;
      if (iid == __uuidof(IUnknown) || iid == __uuidof(IActivateAudioInterfaceCompletionHandler))
        *out = static_cast<IActivateAudioInterfaceCompletionHandler *>(this);
      else if (iid == __uuidof(IAgileObject))
        *out = static_cast<IAgileObject *>(this);
      else return E_NOINTERFACE;
      AddRef();
      return S_OK;
    }
    /** @brief Retain callback ownership. */
    ULONG STDMETHODCALLTYPE AddRef() override { return ++references; }
    /** @brief Release callback ownership. */
    ULONG STDMETHODCALLTYPE Release() override {
      auto count = --references;
      if (!count) delete this;
      return count;
    }
    /** @brief Publish the process capture interface and wake the caller. */
    HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperation *operation) override {
      IUnknown *unknown = nullptr;
      HRESULT activation = E_FAIL;
      result = operation->GetActivateResult(&activation, &unknown);
      if (SUCCEEDED(result)) result = activation;
      if (SUCCEEDED(result) && unknown)
        result = unknown->QueryInterface(__uuidof(IAudioClient), reinterpret_cast<void **>(&client));
      else if (SUCCEEDED(result)) result = E_NOINTERFACE;
      if (unknown) unknown->Release();
      SetEvent(event);
      return S_OK;
    }
  };

  /**
   * @brief Activate only the selected process tree; unsupported systems fail closed.
   * @param pid Retained live emulator process ID.
   * @param output Receives an owned interface on success.
   * @return Activation status; no endpoint fallback is attempted.
   */
  inline HRESULT activate_game_audio(DWORD pid, IAudioClient **output) {
    *output = nullptr;
    auto state = new audio_activation_t();
    if (!state->event) { state->Release(); return E_OUTOFMEMORY; }
    state->parameters.process_id = pid;
    state->property.vt = VT_BLOB;
    state->property.blob.cbSize = sizeof(state->parameters);
    state->property.blob.pBlobData = reinterpret_cast<BYTE *>(&state->parameters);
    IActivateAudioInterfaceAsyncOperation *operation = nullptr;
    HRESULT status = ActivateAudioInterfaceAsync(L"VAD\\Process_Loopback", __uuidof(IAudioClient), &state->property, state, &operation);
    if (SUCCEEDED(status)) {
      if (WaitForSingleObject(state->event, 5000) == WAIT_OBJECT_0) {
        status = state->result;
        if (SUCCEEDED(status)) {
          *output = state->client;
          state->client = nullptr;
        }
      } else status = HRESULT_FROM_WIN32(ERROR_TIMEOUT);
    }
    if (operation) operation->Release();
    state->Release();
    return status;
  }
}
