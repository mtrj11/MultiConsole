"""Render the user's scanned controller meshes; never generate replacement shells.
Run Blender with --background --disable-autoexec --python this_script.
Input files are staged by inspect-controller-imports.py. See REFERENCES.md.
"""
import bpy, bmesh, math, os, json, sys
from mathutils import Vector, Matrix
from bpy_extras.object_utils import world_to_camera_view
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE=os.path.join(ROOT,'local','downloaded-controller-models')
OUT=os.path.join(ROOT,'resources','controller-guides')
PREVIEW='--preview' in sys.argv
metadata={}

def material(name,color):
    m=bpy.data.materials.new(name);m.diffuse_color=(*color,1);m.use_nodes=True
    p=m.node_tree.nodes.get('Principled BSDF');p.inputs['Base Color'].default_value=(*color,1);p.inputs['Roughness'].default_value=.38
    return m

def assign(o,m):
    o.data.materials.clear();o.data.materials.append(m)

def bbox(o):
    pts=[o.matrix_world@Vector(p) for p in o.bound_box]
    return Vector([min(p[i] for p in pts) for i in range(3)]),Vector([max(p[i] for p in pts) for i in range(3)])

def center(o):
    a,b=bbox(o);return (a+b)/2

for system in ['gamecube','n64','wii']:
    bpy.ops.wm.open_mainfile(filepath=os.path.join(BASE,system,'imported.blend'),use_scripts=False)
    scene=bpy.context.scene
    for o in list(bpy.data.objects):
        if o.type not in ('MESH','FONT','CURVE'):bpy.data.objects.remove(o,do_unlink=True)
    if system=='gamecube':
        # The supplied OBJ omits its MTL; rebuild its material assignments using
        # the included texture names. Solid shell material removes texture logos.
        shell=material('Unbranded indigo shell',(.115,.065,.34))
        gray=material('Shoulder plastic',(.55,.56,.58))
        zmat=material('Z shoulder',(.23,.12,.48))
        buttons=material('Original button textures',(.7,.7,.7))
        p=buttons.node_tree.nodes.get('Principled BSDF')
        for suffix,socket in [('BaseColor','Base Color'),('Roughness','Roughness'),('Normal','Normal')]:
            tex=buttons.node_tree.nodes.new('ShaderNodeTexImage')
            tex.image=bpy.data.images.load(os.path.join(BASE,system,'textures','gamecube_controller_blinn11SG_'+suffix+'.png'))
            if suffix!='BaseColor':tex.image.colorspace_settings.name='Non-Color'
            if suffix=='Normal':
                normal=buttons.node_tree.nodes.new('ShaderNodeNormalMap');buttons.node_tree.links.new(tex.outputs['Color'],normal.inputs['Color']);buttons.node_tree.links.new(normal.outputs['Normal'],p.inputs[socket])
            else:buttons.node_tree.links.new(tex.outputs['Color'],p.inputs[socket])
        for o in scene.objects:
            if o.type!='MESH':continue
            old=o.data.materials[0].name
            assign(o,buttons if 'blinn11' in old else (shell if 'blinn9' in old or 'blinn10' in old else (zmat if 'trigger_button' in o.name else gray)))
        rotation=Matrix.Rotation(math.radians(-90),4,'X')
    elif system=='wii':
        for o in list(scene.objects):
            if 'logo' in o.name.lower() or o.name=='Power_Button':bpy.data.objects.remove(o,do_unlink=True)
        # Rebind only supplied textures; no external files from the author's PC.
        for im in list(bpy.data.images):
            name=im.name.split('.png')[0]+'.png'
            path=os.path.join(BASE,system,'textures',name)
            if os.path.isfile(path):im.filepath=path;im.reload()
            elif im.type!='RENDER_RESULT':bpy.data.images.remove(im)
        # A temporary text object provides Blender's built-in font; the source
        # references an external Roboto file that was not included in its archive.
        bpy.ops.object.text_add();temp=bpy.context.object;builtin=temp.data.font
        bpy.data.objects.remove(temp,do_unlink=True)
        for o in scene.objects:
            if o.type=='FONT':o.data.font=builtin
        for font in list(bpy.data.fonts):
            if font!=builtin:bpy.data.fonts.remove(font)
        for m in bpy.data.materials:
            if not m.use_nodes:continue
            for node in m.node_tree.nodes:
                if node.type=='BSDF_PRINCIPLED':
                    node.inputs['Subsurface Weight'].default_value=0
                    node.inputs['Transmission Weight'].default_value=0
                    node.inputs['Roughness'].default_value=.4
        rotation=Matrix.Rotation(math.radians(-80),4,'Y')
    else:
        rotation=Matrix.Identity(4)
        for o in scene.objects:
            if o.type!='MESH':continue
            # Repair imported normals without subdividing or reshaping the mesh.
            bpy.context.view_layer.objects.active=o
            if o.data.has_custom_normals:bpy.ops.mesh.customdata_custom_splitnormals_clear()
            bm=bmesh.new();bm.from_mesh(o.data);bmesh.ops.recalc_face_normals(bm,faces=list(bm.faces));bm.to_mesh(o.data);bm.free()
    # Apply one rigid rotation and uniform scale. Preserve actual mesh proportions.
    objects=[o for o in scene.objects if o.type in ('MESH','FONT','CURVE')]
    matrices={o.name:rotation@o.matrix_world.copy() for o in objects}
    for o in objects:o.parent=None;o.matrix_world=matrices[o.name]
    bpy.context.view_layer.update()
    lo=Vector([min(bbox(o)[0][i] for o in objects) for i in range(3)])
    hi=Vector([max(bbox(o)[1][i] for o in objects) for i in range(3)])
    midpoint=(lo+hi)/2;factor=12/max(hi-lo)
    transform=Matrix.Scale(factor,4)@Matrix.Translation(-midpoint)
    for o in objects:o.matrix_world=transform@o.matrix_world
    bpy.context.view_layer.update()
    # Data for selecting exact button surfaces/anchors without eyeballing old guides.
    with open(os.path.join(BASE,system,'normalized.json'),'w') as f:
        json.dump([dict(name=o.name,min=list(bbox(o)[0]),max=list(bbox(o)[1]),center=list(center(o))) for o in objects],f,indent=2)
    scene.render.engine='CYCLES';scene.cycles.samples=16 if PREVIEW else 48;scene.cycles.use_denoising=True
    scene.render.resolution_x=400 if system=='wii' else 800
    scene.render.resolution_y=720 if system=='wii' else 600;scene.render.resolution_percentage=100
    scene.render.image_settings.file_format='PNG';scene.render.image_settings.color_mode='RGBA';scene.render.film_transparent=True
    scene.world=bpy.data.worlds.new('Guide studio');scene.world.use_nodes=True
    scene.world.node_tree.nodes['Background'].inputs[0].default_value=(.3,.3,.3,1)
    scene.world.node_tree.nodes['Background'].inputs[1].default_value=.4
    scene.view_settings.view_transform='AgX';scene.view_settings.look='AgX - Medium High Contrast'
    for loc,power,size in [((-7,7,14),1800,9),((8,-4,10),1200,8),((-7,6,-12),1800,9),((7,-4,-10),1200,8)]:
        bpy.ops.object.light_add(type='AREA',location=loc);light=bpy.context.object;light.data.energy=power;light.data.shape='DISK';light.data.size=size;light.rotation_euler=(-light.location).to_track_quat('-Z','Y').to_euler()
    metadata[system]={}
    front={};rear={}
    if system=='gamecube':
        front={0:(3.64,1.52,2.35),1:(2.27,.83,2.15),2:(4.92,1.78,2.15),3:(3.26,2.75,2.15),5:(0,1.45,1.85),6:(-1.95,-.6,2.05),7:(-1.95,-1.65,2.05),8:(-2.47,-1.12,2.05),9:(-1.42,-1.12,2.05)}
        front.update({i:(-3.63,1.51,2.85) for i in range(16,20)});front.update({i:(1.94,-1.13,2.45) for i in range(20,24)})
        rear={11:(3.70,3.75,.65),12:(-3.7,2.85,-1.35),13:(3.7,2.85,-1.35),14:(-3.7,2.85,-1.35),15:(3.7,2.85,-1.35)}
    elif system=='n64':
        front={0:(2.37,1.64,1.85),1:(3.23,.68,1.75),5:(.01,1.61,1.80),6:(-3.8,2.70,1.8),7:(-3.8,1.34,1.8),8:(-4.48,2.02,1.8),9:(-3.12,2.02,1.8)}
        front.update({i:(.01,-1.09,2.22) for i in range(16,20)})
        front.update({20:(3.45,2.40,1.80),21:(4.94,2.40,1.80),22:(4.20,3.14,1.80),23:(4.20,1.66,1.80)})
        rear={10:(-3.70,4.58,1.0),11:(3.79,4.47,1.0),12:(.04,2.18,-.9)}
    else:
        # Semantic keys for the Wii guide; do not confuse with RetroPad indexes.
        front={'a':(.03,2.30,1.3),'one':(.01,-2.84,1.3),'two':(.01,-3.87,1.3),'minus':(-.78,.28,1.3),'plus':(.85,.28,1.3),'home':(.03,.29,1.3),'up':(.03,4.6,1.3),'down':(.03,3.55,1.3),'left':(-.5,4.08,1.3),'right':(.56,4.08,1.3)}
        rear={'b':(0,3.19,-1.15)}
    for view,loc in [('front',(0,-3,30)),('rear',(0,9,-30))]:
        bpy.ops.object.camera_add(location=loc);cam=bpy.context.object;cam.name='Guide '+view;cam.rotation_euler=(-cam.location).to_track_quat('-Z','Y').to_euler();cam.data.type='ORTHO';cam.data.ortho_scale={'gamecube':15.5,'n64':19,'wii':14}[system];scene.camera=cam
        bpy.context.view_layer.update()
        for key,point in (front if view=='front' else rear).items():
            projected=world_to_camera_view(scene,cam,Vector(point))
            metadata[system][str(key)]={'view':view,'x':projected.x,'y':1-projected.y}
        scene.render.filepath=os.path.join(OUT,system+'-'+view+'.png');bpy.ops.render.render(write_still=True)
    # Only sanitized, self-contained data is saved for rendering/editing.
    for text in list(bpy.data.texts):bpy.data.texts.remove(text)
    bpy.ops.file.pack_all()
    bpy.context.preferences.filepaths.save_version=0
    bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT,system+'.blend'))
with open(os.path.join(OUT,'anchors.json'),'w') as f:json.dump(metadata,f,indent=2)
