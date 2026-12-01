import bpy, os, json
from mathutils import Vector
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE=os.path.join(ROOT,'local','downloaded-controller-models')
report={}
for system,path in [('gamecube','mesh/gamecube_controller3.obj'),('n64','mesh/N64ControllerLowPoly.Grayobj.obj'),('wii','source/Wiimote - Copy.blend')]:
    path=os.path.join(BASE,system,path)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if path.endswith('.blend'):
        bpy.ops.wm.open_mainfile(filepath=path, use_scripts=False)
    else:
        bpy.ops.wm.obj_import(filepath=path,use_split_groups=True)
    data=[]
    for o in bpy.context.scene.objects:
        if o.type!='MESH': continue
        pts=[o.matrix_world@Vector(p) for p in o.bound_box]
        data.append(dict(name=o.name,vertices=len(o.data.vertices),min=[min(p[i] for p in pts) for i in range(3)],max=[max(p[i] for p in pts) for i in range(3)],materials=[m.name if m else '' for m in o.data.materials]))
    report[system]={'objects':data,'images':[{'name':im.name,'path':im.filepath,'packed':bool(im.packed_file)} for im in bpy.data.images]}
    for o in list(bpy.data.objects):
        if o.type not in ('MESH','CURVE','FONT'):bpy.data.objects.remove(o,do_unlink=True)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(BASE,system,'imported.blend'))
with open(os.path.join(BASE,'inspection.json'),'w') as f:json.dump(report,f,indent=2)
