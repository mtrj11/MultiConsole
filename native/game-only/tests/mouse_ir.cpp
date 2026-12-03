#include "../Dolphin/Source/Core/DolphinLibretro/MouseIR.h"
#include <cassert>
#include <iostream>
int main()
{
  using namespace Libretro::MouseIR;
  for (float x : {0.f, .5f, 1.f}) for (float y : {0.f, .5f, 1.f})
  {
    const auto points=Points(x,y);
    for(unsigned format : {1u,2u,3u})
    {
      const auto bytes=Encode(format,true,x,y);
      for(unsigned i=0;i<2;++i)
      {
        unsigned px,py;
        if(format==1) {
          px=bytes[i?3:0] | (((bytes[2]>>(i?0:4))&3)<<8);
          py=bytes[i?4:1] | (((bytes[2]>>(i?2:6))&3)<<8);
        } else {
          const unsigned p=i*(format==2?3:9);
          px=bytes[p] | (((bytes[p+2]>>4)&3)<<8);
          py=bytes[p+1] | (((bytes[p+2]>>6)&3)<<8);
        }
        assert(px==points[i][0] && py==points[i][1]);
        assert(px<=1023 && py<=767);
      }
      const unsigned used=format==1?5:format==2?6:18;
      for(unsigned i=used;i<36;++i)assert(bytes[i]==255);
      for(auto b:Encode(format,false,x,y))assert(b==255);
    }
  }
  assert(Points(0,.5f)[0][0]>Points(1,.5f)[0][0]);
  assert(Points(.5f,0)[0][1]<Points(.5f,1)[0][1]);
  std::cout<<"PASS: basic, extended, interleaved camera formats, mirroring, edges and invisible pointer\n";
}
