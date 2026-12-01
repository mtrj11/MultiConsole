/* MultiConsole offscreen game frames. GPL-3.0-or-later.
 * The render target is independent of the HWND, including when minimized.
 * The local mapping is restricted to the current Windows user and SYSTEM.
 */
#ifndef MULTICONSOLE_FRAME_H
#define MULTICONSOLE_FRAME_H
#if defined(_WIN32) && !defined(HAVE_OPENGLES)
#include <windows.h>
#include <sddl.h>
extern HWND win32_get_window(void);
#define MC_FRAME_WIDTH 1280
#define MC_FRAME_HEIGHT 720
#define MC_FRAME_BYTES (MC_FRAME_WIDTH * MC_FRAME_HEIGHT * 4)
static struct {
   int initialized, enabled;
   GLuint fbo, texture;
   HANDLE mapping, mutex;
   unsigned char *view, *pixels;
   uint64_t sequence, created;
} mc_frame;

/* Retain the IPC identity across GL context recreation while the consumer holds it. */
static void mc_frame_gpu_free(void)
{
   if (mc_frame.fbo) glDeleteFramebuffers(1, &mc_frame.fbo);
   if (mc_frame.texture) glDeleteTextures(1, &mc_frame.texture);
   mc_frame.fbo = mc_frame.texture = 0;
   mc_frame.initialized = mc_frame.enabled = 0;
}

static void mc_frame_free(void)
{
   if (mc_frame.fbo) glDeleteFramebuffers(1, &mc_frame.fbo);
   if (mc_frame.texture) glDeleteTextures(1, &mc_frame.texture);
   if (mc_frame.view) UnmapViewOfFile(mc_frame.view);
   if (mc_frame.mapping) CloseHandle(mc_frame.mapping);
   if (mc_frame.mutex) CloseHandle(mc_frame.mutex);
   free(mc_frame.pixels);
   memset(&mc_frame, 0, sizeof(mc_frame));
}

static void mc_frame_init(void)
{
   const char *token = getenv("MULTICONSOLE_GAME_INPUT_PIPE");
   char name[128], sddl[256];
   BYTE user_buffer[512];
   DWORD needed;
   HANDLE user_token;
   LPSTR sid = NULL;
   PSECURITY_DESCRIPTOR descriptor = NULL;
   SECURITY_ATTRIBUTES security = {sizeof(SECURITY_ATTRIBUTES), NULL, FALSE};
   FILETIME created, exited, kernel, user;
   unsigned i;
   GLint unpack_buffer;
   mc_frame.initialized = 1;
   if (mc_frame.view) goto gpu;
   if (!token || strlen(token) != 64) return;
   for (i = 0; i < 64; ++i)
      if (!((token[i] >= '0' && token[i] <= '9') || (token[i] >= 'a' && token[i] <= 'f'))) return;
   if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &user_token)) return;
   if (!GetTokenInformation(user_token, TokenUser, user_buffer, sizeof(user_buffer), &needed))
   { CloseHandle(user_token); return; }
   CloseHandle(user_token);
   if (!ConvertSidToStringSidA(((TOKEN_USER*)user_buffer)->User.Sid, &sid)) return;
   snprintf(sddl, sizeof(sddl), "D:P(A;;GA;;;SY)(A;;GA;;;%s)", sid);
   LocalFree(sid);
   if (!ConvertStringSecurityDescriptorToSecurityDescriptorA(sddl, SDDL_REVISION_1, &descriptor, NULL)) return;
   security.lpSecurityDescriptor = descriptor;
   snprintf(name, sizeof(name), "Local\\MultiConsoleFrameLock-%s", token);
   mc_frame.mutex = CreateMutexA(&security, FALSE, name);
   if (!mc_frame.mutex || GetLastError() == ERROR_ALREADY_EXISTS) goto fail;
   snprintf(name, sizeof(name), "Local\\MultiConsoleFrames-%s", token);
   mc_frame.mapping = CreateFileMappingA(INVALID_HANDLE_VALUE, &security, PAGE_READWRITE, 0, 64 + MC_FRAME_BYTES, name);
   if (!mc_frame.mapping || GetLastError() == ERROR_ALREADY_EXISTS) goto fail;
   mc_frame.view = (unsigned char*)MapViewOfFile(mc_frame.mapping, FILE_MAP_WRITE, 0, 0, 64 + MC_FRAME_BYTES);
   mc_frame.pixels = (unsigned char*)calloc(1, MC_FRAME_BYTES);
   if (!mc_frame.view || !mc_frame.pixels || !GetProcessTimes(GetCurrentProcess(), &created, &exited, &kernel, &user)) goto fail;
   mc_frame.created = ((uint64_t)created.dwHighDateTime << 32) | created.dwLowDateTime;
gpu:
   glGenTextures(1, &mc_frame.texture);
   glBindTexture(GL_TEXTURE_2D, mc_frame.texture);
   glGetIntegerv(GL_PIXEL_UNPACK_BUFFER_BINDING, &unpack_buffer);
   glBindBuffer(GL_PIXEL_UNPACK_BUFFER, 0);
   glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, MC_FRAME_WIDTH, MC_FRAME_HEIGHT, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
   glBindBuffer(GL_PIXEL_UNPACK_BUFFER, unpack_buffer);
   glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
   glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
   glGenFramebuffers(1, &mc_frame.fbo);
   glBindFramebuffer(GL_FRAMEBUFFER, mc_frame.fbo);
   glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, mc_frame.texture, 0);
   if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) goto fail;
   glBindTexture(GL_TEXTURE_2D, 0);
   mc_frame.enabled = 1;
   LocalFree(descriptor);
   RARCH_LOG("[MultiConsole] Direct game frames enabled: 1280x720; minimized playback stays live.\n");
   return;
fail:
   LocalFree(descriptor);
   mc_frame_free();
   mc_frame.initialized = 1;
   RARCH_ERR("[MultiConsole] Direct frame channel unavailable. Hosting cannot start.\n");
}

/* Export top-down BGRA under a bounded local lock, then draw the host preview.
 * No desktop/window readback is used; a slow consumer can only drop a frame.
 */
static void mc_frame_present(unsigned preview_width, unsigned preview_height)
{
   GLint pack_buffer, alignment, row_length, skip_rows, skip_pixels;
   LARGE_INTEGER qpc;
   DWORD locked;
   uint32_t value;
   unsigned y;
   RECT preview;
   HWND preview_window = win32_get_window();
   if (!mc_frame.enabled) return;
   glBindFramebuffer(GL_FRAMEBUFFER, mc_frame.fbo);
   glGetIntegerv(GL_PIXEL_PACK_BUFFER_BINDING, &pack_buffer);
   glGetIntegerv(GL_PACK_ALIGNMENT, &alignment);
   glGetIntegerv(GL_PACK_ROW_LENGTH, &row_length);
   glGetIntegerv(GL_PACK_SKIP_ROWS, &skip_rows);
   glGetIntegerv(GL_PACK_SKIP_PIXELS, &skip_pixels);
   glBindBuffer(GL_PIXEL_PACK_BUFFER, 0);
   glPixelStorei(GL_PACK_ALIGNMENT, 4);
   glPixelStorei(GL_PACK_ROW_LENGTH, 0);
   glPixelStorei(GL_PACK_SKIP_ROWS, 0);
   glPixelStorei(GL_PACK_SKIP_PIXELS, 0);
   glReadBuffer(GL_COLOR_ATTACHMENT0);
   /* Discard pre-existing errors, then publish only a successful readback. */
   for (unsigned error_count = 0; error_count < 8 && glGetError() != GL_NO_ERROR; ++error_count) {}
   glReadPixels(0, 0, MC_FRAME_WIDTH, MC_FRAME_HEIGHT, GL_BGRA, GL_UNSIGNED_BYTE, mc_frame.pixels);
   const GLenum read_error = glGetError();
   QueryPerformanceCounter(&qpc);
   glBindBuffer(GL_PIXEL_PACK_BUFFER, pack_buffer);
   glPixelStorei(GL_PACK_ALIGNMENT, alignment);
   glPixelStorei(GL_PACK_ROW_LENGTH, row_length);
   glPixelStorei(GL_PACK_SKIP_ROWS, skip_rows);
   glPixelStorei(GL_PACK_SKIP_PIXELS, skip_pixels);
   locked = read_error == GL_NO_ERROR ? WaitForSingleObject(mc_frame.mutex, 0) : WAIT_TIMEOUT;
   if (locked == WAIT_OBJECT_0 || locked == WAIT_ABANDONED)
   {
      memset(mc_frame.view, 0, 64);
      memcpy(mc_frame.view, "MCFRAME1", 8);
      value = MC_FRAME_WIDTH; memcpy(mc_frame.view + 8, &value, 4);
      value = MC_FRAME_HEIGHT; memcpy(mc_frame.view + 12, &value, 4);
      value = MC_FRAME_WIDTH * 4; memcpy(mc_frame.view + 16, &value, 4);
      value = GetCurrentProcessId(); memcpy(mc_frame.view + 20, &value, 4);
      ++mc_frame.sequence; memcpy(mc_frame.view + 24, &mc_frame.sequence, 8);
      memcpy(mc_frame.view + 32, &qpc.QuadPart, 8);
      memcpy(mc_frame.view + 40, &mc_frame.created, 8);
      for (y = 0; y < MC_FRAME_HEIGHT; ++y)
         memcpy(mc_frame.view + 64 + y * MC_FRAME_WIDTH * 4,
            mc_frame.pixels + (MC_FRAME_HEIGHT - 1 - y) * MC_FRAME_WIDTH * 4, MC_FRAME_WIDTH * 4);
      ReleaseMutex(mc_frame.mutex);
   }
   glBindFramebuffer(GL_DRAW_FRAMEBUFFER, 0);
   glDisable(GL_SCISSOR_TEST);
   /* The host preview has independent dimensions; glcore's dimensions describe
    * the fixed stream surface. Never use those as the resized HWND dimensions. */
   if (!IsIconic(preview_window) && GetClientRect(preview_window, &preview))
   {
      unsigned draw_width, draw_height, left, bottom;
      preview_width = preview.right;
      preview_height = preview.bottom;
      draw_width = preview_width;
      draw_height = preview_width * MC_FRAME_HEIGHT / MC_FRAME_WIDTH;
      if (draw_height > preview_height)
      {
         draw_height = preview_height;
         draw_width = preview_height * MC_FRAME_WIDTH / MC_FRAME_HEIGHT;
      }
      left = (preview_width - draw_width) / 2;
      bottom = (preview_height - draw_height) / 2;
      glClearColor(0, 0, 0, 1);
      glClear(GL_COLOR_BUFFER_BIT);
      if (draw_width && draw_height)
         glBlitFramebuffer(0, 0, MC_FRAME_WIDTH, MC_FRAME_HEIGHT, left, bottom,
            left + draw_width, bottom + draw_height, GL_COLOR_BUFFER_BIT, GL_LINEAR);
   }
   glBindFramebuffer(GL_FRAMEBUFFER, 0);
}
#else
static struct { int initialized, enabled; unsigned fbo; } mc_frame;
static void mc_frame_init(void) { mc_frame.initialized = 1; }
static void mc_frame_free(void) {}
static void mc_frame_gpu_free(void) {}
static void mc_frame_present(unsigned w, unsigned h) {}
#endif
#endif
