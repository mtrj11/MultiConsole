/* MultiConsole local-only P2 input. GPL-3.0-or-later, like RetroArch.
 * No Windows keyboard events are injected. The pipe exists only for LAN launches.
 */
#ifndef MULTICONSOLE_PIPE_H
#define MULTICONSOLE_PIPE_H
#ifdef _WIN32
#include <windows.h>
#include <sddl.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>

static struct {
   int initialized, enabled, phase;
   HANDLE pipe;
   OVERLAPPED overlapped;
   unsigned char packet[304], token[32];
   unsigned wii_mask, packet_size;
   unsigned char wii[256];
   uint32_t sequence;
   uint16_t buttons[3];
   int16_t axes[3][4];
   ULONGLONG last_valid;
} mc_pipe;

static void mc_pipe_clear(void)
{
   memset(mc_pipe.buttons, 0, sizeof(mc_pipe.buttons));
   memset(mc_pipe.axes, 0, sizeof(mc_pipe.axes));
   mc_pipe.last_valid = 0;
   memset(mc_pipe.wii,0,sizeof(mc_pipe.wii));
   { unsigned p; float gravity=1; for(p=0;p<4;++p) { memcpy(mc_pipe.wii+64*p+16,&gravity,4); memcpy(mc_pipe.wii+64*p+60,&gravity,4); } }
}

static void mc_pipe_connect(void)
{
   BOOL result;
   mc_pipe_clear();
   mc_pipe.sequence = 0;
   ResetEvent(mc_pipe.overlapped.hEvent);
   result = ConnectNamedPipe(mc_pipe.pipe, &mc_pipe.overlapped);
   mc_pipe.phase = (result || GetLastError() == ERROR_PIPE_CONNECTED) ? 2 : 1;
   if (!result && mc_pipe.phase == 1 && GetLastError() != ERROR_IO_PENDING)
      mc_pipe.phase = -1;
}

static void mc_pipe_init(void)
{
   const char *token = getenv("MULTICONSOLE_GAME_INPUT_PIPE");
   char name[128], sddl[256];
   HANDLE process_token = NULL;
   BYTE user_buffer[512];
   DWORD needed = 0;
   LPSTR sid = NULL;
   PSECURITY_DESCRIPTOR descriptor = NULL;
   SECURITY_ATTRIBUTES security = { sizeof(SECURITY_ATTRIBUTES), NULL, FALSE };
   unsigned i;
   mc_pipe.initialized = 1;
   if (!token) return;
   { const char *mask=getenv("MULTICONSOLE_WII_MASK"); mc_pipe.wii_mask=mask?strtoul(mask,NULL,10)&15:0; }
   mc_pipe.packet_size=mc_pipe.wii_mask?304:80;
   /* An invalid LAN channel must never fall back to ordinary P2 keyboard input. */
   mc_pipe.enabled = 1;
   mc_pipe.phase = -1;
   mc_pipe.pipe = INVALID_HANDLE_VALUE;
   if (strlen(token) != 64) return;
   for (i = 0; i < 64; ++i)
      if (!((token[i] >= '0' && token[i] <= '9') || (token[i] >= 'a' && token[i] <= 'f'))) return;
   for (i = 0; i < 32; ++i)
   {
      unsigned a = token[2*i], b = token[2*i+1];
      mc_pipe.token[i] = (unsigned char)(((a <= '9' ? a-'0' : a-'a'+10) << 4) | (b <= '9' ? b-'0' : b-'a'+10));
   }
   snprintf(name, sizeof(name), "\\\\.\\pipe\\MultiConsoleGame-%s", token);
   if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &process_token)) return;
   if (!GetTokenInformation(process_token, TokenUser, user_buffer, sizeof(user_buffer), &needed))
   { CloseHandle(process_token); return; }
   CloseHandle(process_token);
   if (!ConvertSidToStringSidA(((TOKEN_USER *)user_buffer)->User.Sid, &sid)) return;
   snprintf(sddl, sizeof(sddl), "D:P(A;;GA;;;SY)(A;;GA;;;%s)", sid);
   LocalFree(sid);
   if (!ConvertStringSecurityDescriptorToSecurityDescriptorA(sddl, SDDL_REVISION_1, &descriptor, NULL)) return;
   security.lpSecurityDescriptor = descriptor;
   mc_pipe.pipe = CreateNamedPipeA(name, PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 4096, 0, &security);
   LocalFree(descriptor);
   if (mc_pipe.pipe == INVALID_HANDLE_VALUE) return;
   mc_pipe.overlapped.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
   if (!mc_pipe.overlapped.hEvent) { CloseHandle(mc_pipe.pipe); mc_pipe.pipe = INVALID_HANDLE_VALUE; return; }
   mc_pipe_connect();
}

static void mc_pipe_poll(void)
{
   unsigned iteration;
   DWORD bytes = 0;
   /* At most eight packets per poll prevents a writer from stalling emulation. */
   for (iteration = 0; iteration < 8 && mc_pipe.phase > 0; ++iteration)
   {
      if (mc_pipe.phase == 1 || mc_pipe.phase == 3)
      {
         if (!GetOverlappedResult(mc_pipe.pipe, &mc_pipe.overlapped, &bytes, FALSE))
         {
            if (GetLastError() == ERROR_IO_INCOMPLETE) break;
            DisconnectNamedPipe(mc_pipe.pipe);
            mc_pipe_connect();
            break;
         }
         if (mc_pipe.phase == 1) mc_pipe.phase = 2;
         else mc_pipe.phase = 4;
      }
      if (mc_pipe.phase == 2)
      {
         ResetEvent(mc_pipe.overlapped.hEvent);
         if (ReadFile(mc_pipe.pipe, mc_pipe.packet, mc_pipe.packet_size, &bytes, &mc_pipe.overlapped)) mc_pipe.phase = 4;
         else if (GetLastError() == ERROR_IO_PENDING) { mc_pipe.phase = 3; break; }
         else { DisconnectNamedPipe(mc_pipe.pipe); mc_pipe_connect(); break; }
      }
      if (mc_pipe.phase == 4)
      {
         uint32_t sequence;
         memcpy(&sequence, mc_pipe.packet + 8, 4);
         unsigned player;
         if (bytes != mc_pipe.packet_size || memcmp(mc_pipe.packet, mc_pipe.wii_mask?"MCWI\2\4\0\0":"MCGP\2\3\0\0", 8) ||
             memcmp(mc_pipe.packet + (mc_pipe.wii_mask?272:48), mc_pipe.token, 32) || sequence <= mc_pipe.sequence ||
             (!mc_pipe.wii_mask && memcmp(mc_pipe.packet + 42, "\0\0\0\0\0\0", 6)))
         { DisconnectNamedPipe(mc_pipe.pipe); mc_pipe_connect(); break; }
         if (mc_pipe.wii_mask) {
            uint32_t mask; int valid=1; memcpy(&mask,mc_pipe.packet+12,4);
            if(mask!=mc_pipe.wii_mask) valid=0;
            for(player=0;player<4;++player) {
               const unsigned char *s=mc_pipe.packet+16+64*player; unsigned n;
               if(s[2]>3 || s[3]>15) valid=0;
               for(n=0;n<6;++n) { float f; memcpy(&f,s+8+4*n,4); if(!isfinite(f) || fabsf(f)>(n<3?16:40)) valid=0; }
               if(s[48]>3 || s[48]==2 || s[49] || s[50] || s[51]) valid=0;
               for(n=0;n<3;++n) { float f; memcpy(&f,s+52+4*n,4); if(!isfinite(f) || fabsf(f)>16) valid=0; }
            }
            if(!valid) { DisconnectNamedPipe(mc_pipe.pipe); mc_pipe_connect(); break; }
            memcpy(mc_pipe.wii,mc_pipe.packet+16,256);
         } else {
         for (player = 0; player < 3; ++player)
         {
            memcpy(&mc_pipe.buttons[player], mc_pipe.packet + 12 + 10*player, 2);
            memcpy(mc_pipe.axes[player], mc_pipe.packet + 14 + 10*player, 8);
         }
         }
         mc_pipe.sequence = sequence;
         mc_pipe.last_valid = GetTickCount64();
         mc_pipe.phase = 2;
      }
   }
   if (GetTickCount64() - mc_pipe.last_valid > 250) mc_pipe_clear();
}

/* Return handled only for P2 in a launch that explicitly enabled this channel. */
static int mc_pipe_state(unsigned port, unsigned device, unsigned idx, unsigned id, int16_t *result)
{
   if (!mc_pipe.initialized) mc_pipe_init();
   if (mc_pipe.enabled && mc_pipe.wii_mask) {
      const unsigned char *s;
      *result=0;
      if(port>3 || !(mc_pipe.wii_mask&(1u<<port))) return 1;
      s=mc_pipe.wii+64*port;
      if(device==RETRO_DEVICE_JOYPAD) { uint16_t buttons; memcpy(&buttons,s,2); if(id==RETRO_DEVICE_ID_JOYPAD_MASK)*result=(int16_t)buttons; else if(id<16)*result=(buttons>>id)&1; }
      else if(device==RETRO_DEVICE_ANALOG && idx==0 && id<2) memcpy(result,s+4+2*id,2);
      else if(device==RETRO_DEVICE_POINTER && idx<4) {
         if(id==RETRO_DEVICE_ID_POINTER_PRESSED)*result=(s[3]>>idx)&1;
         else if(id==RETRO_DEVICE_ID_POINTER_X || id==RETRO_DEVICE_ID_POINTER_Y) memcpy(result,s+32+4*idx+2*(id==RETRO_DEVICE_ID_POINTER_Y),2);
         else if(id==RETRO_DEVICE_ID_POINTER_COUNT) { unsigned n; for(n=0;n<4;++n)*result+=(s[3]>>n)&1; }
      }
      return 1;
   }
   if (!mc_pipe.enabled || port < 1 || port > 3) return 0;
   *result = 0;
   if (device == RETRO_DEVICE_JOYPAD)
   {
      if (id == RETRO_DEVICE_ID_JOYPAD_MASK) *result = (int16_t)mc_pipe.buttons[port - 1];
      else if (id < 16) *result = (mc_pipe.buttons[port - 1] >> id) & 1;
   }
   else if (device == RETRO_DEVICE_ANALOG && idx < 2 && id < 2)
      *result = mc_pipe.axes[port - 1][idx * 2 + id];
   return 1;
}
static int mc_pipe_sensor_port(unsigned port) {
   if(!mc_pipe.initialized) mc_pipe_init();
   return mc_pipe.enabled && mc_pipe.wii_mask && port<4 && (mc_pipe.wii_mask&(1u<<port));
}
static float mc_pipe_sensor(unsigned port,unsigned id) {
   float value=0;
   if(mc_pipe_sensor_port(port) && id<=RETRO_SENSOR_GYROSCOPE_Z) memcpy(&value,mc_pipe.wii+64*port+8+4*id,4);
   if(mc_pipe_sensor_port(port) && id>=0x100 && id<=0x102) memcpy(&value,mc_pipe.wii+64*port+52+4*(id-0x100),4);
   if(mc_pipe_sensor_port(port) && id==0x103) value=(mc_pipe.wii[64*port+48]&1)?1.f:0.f;
   return value;
}
#endif
#endif
