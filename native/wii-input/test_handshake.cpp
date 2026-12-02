// Exercise the production synchronous decoder with deterministic transport failures.
#include "wiiuse/wiiuse.h"
extern "C" {
#include "wiiuse/io.h"
#include "wiiuse/events.h"
#include "wiiuse/motion_plus.h"
}
#include <cassert>
#include <cstring>
#include <iostream>
static unsigned long ticks;
static int mode, replies;
extern "C" unsigned long __wrap_wiiuse_os_ticks() { return ticks; }
extern "C" void __wrap_wiiuse_millisleep(int ms) { ticks += ms; }
extern "C" int __wrap_wiiuse_os_write(wiimote_t*, byte, byte*, int) { return 1; }
extern "C" int __wrap_wiiuse_os_read(wiimote_t*, byte* out, int len) {
    ticks += 100;
    if (!mode || (mode==5 && replies)) return 0;
    memset(out, 0, len); out[0]=WM_RPT_READ; out[3]=0x70;
    out[5]=mode==2?0x20:0x16; // wrong address or accelerometer calibration
    if (mode==3) out[3]=0x71; // device read error
    if (mode==4) out[3]=0x30; // fewer declared bytes than requested
    for (int i=0;i<8;++i) out[6+i]=byte(i+10);
    ++replies; return 1;
}
int main() {
    wiimote_t remote{}; WIIMOTE_ENABLE_STATE((&remote),WIIMOTE_STATE_CONNECTED);
    for (mode=0;mode<=4;++mode) {
        ticks=0; replies=0; byte data[8]; memset(data,0xa5,sizeof(data));
        int ok=wiiuse_read_data_sync(&remote,1,0x16,8,data);
        assert(ok==(mode==1));
        assert(ticks<=WIIUSE_READ_TIMEOUT+200);
        for(int i=0;i<8;++i)assert(data[i]==(ok?i+10:0xa5));
    }
    mode=0; ticks=0;
    WIIMOTE_ENABLE_STATE((&remote),WIIMOTE_STATE_MPLUS_PRESENT);
    wiiuse_probe_motion_plus(&remote);
    assert(!WIIMOTE_IS_SET((&remote),WIIMOTE_STATE_MPLUS_PRESENT));
    ticks=0; WIIMOTE_ENABLE_STATE((&remote),WIIMOTE_STATE_EXP_HANDSHAKE);
    handshake_expansion(&remote,nullptr,0);
    assert(!WIIMOTE_IS_SET((&remote),WIIMOTE_STATE_EXP_HANDSHAKE));
    assert(!WIIMOTE_IS_SET((&remote),WIIMOTE_STATE_EXP));
    assert(ticks<7000);
    ticks=0; WIIMOTE_DISABLE_STATE((&remote),WIIMOTE_STATE_CONNECTED);
    byte data[32]{}; assert(wiiuse_wait_report(&remote,WM_RPT_READ,data,32,5000)==-1);
    assert(ticks==0);
    mode=5; ticks=0; replies=0;
    WIIMOTE_ENABLE_STATE((&remote),WIIMOTE_STATE_CONNECTED);
    wiiuse_handshake(&remote,nullptr,0);
    assert(!WIIMOTE_IS_CONNECTED((&remote)));
    assert(!WIIMOTE_IS_SET((&remote),WIIMOTE_STATE_HANDSHAKE_COMPLETE));
    assert(ticks<6500);
    std::cout<<"PASS: valid read, timeout budgets, wrong address, device error, short reply, failed extensions, disconnect and missing status after calibration\n";
}
