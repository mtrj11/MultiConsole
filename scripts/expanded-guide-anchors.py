"""Write inspected button locations for the fixed Blender camera renders.

Coordinates refer to the supplied controller meshes, not host gamepad indexes.
Keep the front and shoulder render framing in finish-expanded-controller-guides.py.
"""
from pathlib import Path
import json

ROOT=Path(__file__).resolve().parents[1]
FRONT={
    'gb':{0:(442,487),1:(376,518),4:(245,604),5:(313,604),6:(184,478),7:(184,535),8:(151,508),9:(214,508)},
    'gba':{0:(562,445),1:(506,460),4:(422,585),5:(478,585),6:(366,435),7:(366,478),8:(344,455),9:(389,455)},
    'ps1':{0:(720,276),1:(660,336),2:(660,218),3:(599,278),4:(405,326),5:(493,326),6:(238,236),7:(238,320),8:(196,276),9:(277,276)},
    'ps3':{0:(720,267),1:(668,320),2:(669,215),3:(616,267),4:(381,268),5:(516,268),6:(232,233),7:(232,310),8:(191,269),9:(271,269)},
    'ps2':{0:(764,310),1:(703,364),2:(703,255),3:(645,310),4:(427,306),5:(550,306),6:(286,264),7:(286,345),8:(249,305),9:(325,305)},
    'xbox':{0:(700,221),1:(646,273),2:(646,160),3:(588,221),4:(187,335),5:(180,283),6:(345,284),7:(345,350),8:(314,319),9:(382,319),10:(665,345),11:(710,300)},
    'xbox360':{0:(722,203),1:(669,258),2:(664,147),3:(609,203),4:(372,203),5:(530,203),6:(331,290),7:(331,368),8:(289,330),9:(371,330)},
}
REAR={
    'gb':{},'gba':{10:(604,358),11:(294,358)},
    'ps1':{10:(660,420),11:(240,420),12:(660,475),13:(240,475)},
    'ps3':{10:(675,423),11:(228,423),12:(667,505),13:(230,505)},
    'ps2':{10:(620,338),11:(202,415),12:(642,420),13:(219,501)},
    'xbox':{12:(655,285),13:(245,285)},
    'xbox360':{10:(650,432),11:(250,432),12:(650,490),13:(250,490)},
}
for system,left,right in [('ps3',(339,375),(560,375)),('ps2',(387,418),(600,423)),
                          ('xbox',(242,196),(551,287)),('xbox360',(240,175),(548,321))]:
    FRONT[system][14]=left;FRONT[system][15]=right
    FRONT[system].update({i:left for i in range(16,20)})
    FRONT[system].update({i:right for i in range(20,24)})
result={}
for system,points in FRONT.items():
    width,height=(600,800) if system=='gb' else (900,700)
    result[system]={str(i):dict(view=view,x=x/width,y=y/height)
                    for view,values in [('front',points),('rear',REAR[system])]
                    for i,(x,y) in values.items()}
(ROOT/'resources/controller-guides/expanded-anchors.json').write_text(json.dumps(result,indent=2)+'\n',encoding='utf-8')
