"""Make unbranded controller guide renders from the sanitized imports.

Blender --background --disable-autoexec --python this_script
Use --publish only after inspecting the generated front/shoulder views.
"""
from pathlib import Path
import math, sys
import bpy, bmesh
from mathutils import Matrix, Vector
from bpy_extras.object_utils import world_to_camera_view

ROOT=Path(__file__).resolve().parents[1]
BASE=ROOT/'local/controller-models-v1'
PUBLISH='--publish' in sys.argv
OUT=ROOT/'resources/controller-guides' if PUBLISH else BASE/'finished'
OUT.mkdir(exist_ok=True)

def plain(name,color):
    mat=bpy.data.materials.new(name);mat.use_nodes=True
    bsdf=mat.node_tree.nodes.get('Principled BSDF')
    bsdf.inputs['Base Color'].default_value=(*color,1);bsdf.inputs['Roughness'].default_value=.4
    return mat

def cover(mat,center,half,color,round_xy=False):
    if not mat or not mat.use_nodes:return
    tree=mat.node_tree;bsdf=tree.nodes.get('Principled BSDF')
    if not bsdf:return
    # A solid material patch removes branding without modifying source textures.
    # Position is evaluated after the rigid model transform; no mesh proportions change.
    geom=tree.nodes.new('ShaderNodeNewGeometry');xyz=tree.nodes.new('ShaderNodeSeparateXYZ')
    tree.links.new(geom.outputs['Position'],xyz.inputs[0]);masks=[];distances=[]
    for i in range(3):
        sub=tree.nodes.new('ShaderNodeMath');sub.operation='SUBTRACT';sub.inputs[1].default_value=center[i]
        tree.links.new(xyz.outputs[i],sub.inputs[0])
        absolute=tree.nodes.new('ShaderNodeMath');absolute.operation='ABSOLUTE';tree.links.new(sub.outputs[0],absolute.inputs[0])
        distances.append(absolute.outputs[0])
        limit=tree.nodes.new('ShaderNodeMapRange');limit.interpolation_type='SMOOTHSTEP'
        limit.inputs['From Min'].default_value=half[i]*.8;limit.inputs['From Max'].default_value=half[i]
        limit.inputs['To Min'].default_value=1;limit.inputs['To Max'].default_value=0
        tree.links.new(absolute.outputs[0],limit.inputs['Value']);masks.append(limit.outputs['Result'])
    first=tree.nodes.new('ShaderNodeMath');first.operation='MULTIPLY';tree.links.new(masks[0],first.inputs[0]);tree.links.new(masks[1],first.inputs[1])
    if round_xy:
        squares=[]
        for i in range(2):
            scale=tree.nodes.new('ShaderNodeMath');scale.operation='DIVIDE';scale.inputs[1].default_value=half[i];tree.links.new(distances[i],scale.inputs[0])
            square=tree.nodes.new('ShaderNodeMath');square.operation='MULTIPLY';tree.links.new(scale.outputs[0],square.inputs[0]);tree.links.new(scale.outputs[0],square.inputs[1]);squares.append(square.outputs[0])
        distance=tree.nodes.new('ShaderNodeMath');distance.operation='ADD';tree.links.new(squares[0],distance.inputs[0]);tree.links.new(squares[1],distance.inputs[1])
        circle=tree.nodes.new('ShaderNodeMapRange');circle.interpolation_type='SMOOTHSTEP'
        circle.inputs['From Min'].default_value=.85;circle.inputs['From Max'].default_value=1
        circle.inputs['To Min'].default_value=1;circle.inputs['To Max'].default_value=0;tree.links.new(distance.outputs[0],circle.inputs['Value'])
        first=circle
    last=tree.nodes.new('ShaderNodeMath');last.operation='MULTIPLY';tree.links.new(first.outputs[0],last.inputs[0]);tree.links.new(masks[2],last.inputs[1])
    mix=tree.nodes.new('ShaderNodeMixRGB');mix.blend_type='MIX'
    if bsdf.inputs['Base Color'].is_linked:tree.links.new(bsdf.inputs['Base Color'].links[0].from_socket,mix.inputs[1])
    else:mix.inputs[1].default_value=bsdf.inputs['Base Color'].default_value
    mix.inputs[2].default_value=(*color,1);tree.links.new(last.outputs[0],mix.inputs[0]);tree.links.new(mix.outputs[0],bsdf.inputs['Base Color'])
    if bsdf.inputs['Normal'].is_linked:
        nm=tree.nodes.new('ShaderNodeMixRGB');nm.blend_type='MIX'
        tree.links.new(bsdf.inputs['Normal'].links[0].from_socket,nm.inputs[1])
        tree.links.new(geom.outputs['Normal'],nm.inputs[2]);tree.links.new(last.outputs[0],nm.inputs[0])
        tree.links.new(nm.outputs[0],bsdf.inputs['Normal'])

for system in ['gb','gba','ps1','xbox','xbox360','ps3','ps2']:
    if '--only' in sys.argv and system!=sys.argv[sys.argv.index('--only')+1]:continue
    bpy.ops.wm.open_mainfile(filepath=str(BASE/(system+'-clean.blend')),use_scripts=False)
    scene=bpy.context.scene
    objects=[o for o in scene.objects if o.type in ('MESH','CURVE','FONT')]
    for obj in list(bpy.data.objects):
        if obj not in objects:bpy.data.objects.remove(obj,do_unlink=True)
    rotation=Matrix.Identity(4)
    if system in ('gb','ps3','ps2'):rotation=Matrix.Rotation(-math.pi/2,4,'X')
    # The PS2 scan's face points along +Y with its top along -Z. Viewing the
    # translucent back had appeared mirrored; rotate instead of reflecting it.
    if system=='ps2':rotation=Matrix.Rotation(math.pi/2,4,'X')
    if system=='xbox':rotation=Matrix(((0,1,0,0),(0,0,1,0),(1,0,0,0),(0,0,0,1)))
    if system=='xbox360':rotation=Matrix.Rotation(math.radians(-35),4,'X')
    for obj in objects:obj.matrix_world=rotation@obj.matrix_world
    if system=='gb':
        shell=plain('Unbranded shell',(.61,.6,.53));dark=plain('Controls',(.035,.035,.04))
        red=plain('Face buttons',(.31,.025,.09));screen=plain('Screen',(.16,.20,.10))
        cover(shell,(0,2.4,1.4),(2.6,1.95,.8),(.17,.18,.18))
        for obj in objects:
            mat=red if 'ButtonA' in obj.name else screen if 'Screen' in obj.name else dark if any(s in obj.name for s in ('Button','Volume','Brightness','PowerSwitch')) else shell
            obj.data.materials.clear();obj.data.materials.append(mat)
    if system=='ps1':
        for name in ['polySurface538','polySurface563']:
            obj=bpy.data.objects.get(name)
            if obj:bpy.data.objects.remove(obj,do_unlink=True)
    if system=='gba':
        for obj in objects:
            if obj.type!='MESH':continue
            excluded={i for i,m in enumerate(obj.data.materials) if m and (m.name=='TEXT_White' or m.name.startswith('Pokemon_'))}
            bm=bmesh.new();bm.from_mesh(obj.data)
            bmesh.ops.delete(bm,geom=[f for f in bm.faces if f.material_index in excluded],context='FACES')
            bm.to_mesh(obj.data);bm.free()
        for mat in bpy.data.materials:
            if mat.name=='GB_Silver_Base':
                bsdf=mat.node_tree.nodes.get('Principled BSDF')
                for link in list(bsdf.inputs['Base Color'].links):mat.node_tree.links.remove(link)
                bsdf.inputs['Base Color'].default_value=(.45,.46,.48,1)
    for mat in bpy.data.materials:
        # Some scan exports use translucent defaults. Mapping references must
        # show the shell and its visible controls, never surfaces behind it.
        if mat.use_nodes:
            bsdf=mat.node_tree.nodes.get('Principled BSDF')
            if bsdf:
                for name,value in [('Alpha',1),('Transmission Weight',0)]:
                    for link in list(bsdf.inputs[name].links):mat.node_tree.links.remove(link)
                    bsdf.inputs[name].default_value=value
        if system=='ps3':
            cover(mat,(0,1.8,1.3),(1.65,.45,2),(.33,.012,.008))
            cover(mat,(-.054,.362,1.231),(.23,.23,1),(.025,.025,.025),True)
            cover(mat,(0,2.6,0),(1.9,.65,4),(.33,.012,.008))
            cover(mat,(1.6,2.1,.727),(.6,.5,4),(.33,.012,.008))
        elif system=='ps2':
            cover(mat,(.54,1.13,0),(1.1,.40,4),(.48,.51,.45))
            cover(mat,(.55,.55,0),(.7,.40,4),(.48,.51,.45))
        elif system=='xbox':
            cover(mat,(0,1.6,2.7),(.9,.9,2),(.012,.012,.012))
            cover(mat,(0,2.989,.862),(.35,.15,1),(.012,.012,.012))
        elif system=='xbox360':
            cover(mat,(-.046,1.571,.774),(.33,.33,1),(.25,.25,.25),True)
            cover(mat,(-.046,2.397,.159),(.4,.18,.45),(.012,.012,.012))
            for point,color in [((1.872,1.107,.751),(.055,.48,.03)),((2.336,1.602,.646),(.55,.02,.015)),((1.346,1.588,.778),(.025,.21,.7)),((1.828,2.093,.669),(.8,.48,.015))]:
                cover(mat,point,(.19,.19,1),color,True)
    if system=='xbox360':
        white=plain('Button legends',(.9,.9,.9))
        for label,point in [('A',(1.872,1.107,.751)),('B',(2.336,1.602,.646)),('X',(1.346,1.588,.778)),('Y',(1.828,2.093,.669))]:
            bpy.ops.object.text_add(location=(point[0],point[1],point[2]+.035))
            obj=bpy.context.object;obj.name='Guide '+label;obj.data.body=label;obj.data.size=.22;obj.data.align_x='CENTER';obj.data.align_y='CENTER';obj.data.materials.append(white)
    scene.render.engine='CYCLES';scene.cycles.samples=48 if PUBLISH else 12
    scene.cycles.use_denoising=True
    scene.render.resolution_x=600 if system=='gb' else 900
    scene.render.resolution_y=800 if system=='gb' else 700
    scene.render.resolution_percentage=100
    scene.render.image_settings.file_format='PNG';scene.render.image_settings.color_mode='RGBA';scene.render.film_transparent=True
    scene.world=bpy.data.worlds.new('Guide studio');scene.world.use_nodes=True
    scene.world.node_tree.nodes['Background'].inputs[0].default_value=(.5,.5,.5,1)
    scene.world.node_tree.nodes['Background'].inputs[1].default_value=.6
    scene.view_settings.view_transform='AgX';scene.view_settings.look='AgX - Medium High Contrast'
    for loc,energy in [((-9,-8,15),1900),((8,4,12),1700),((0,10,-12),1600),((-10,1,-9),1200)]:
        bpy.ops.object.light_add(type='AREA',location=loc);obj=bpy.context.object
        obj.data.energy=energy;obj.data.size=9;obj.data.shape='DISK'
        obj.rotation_euler=(-obj.location).to_track_quat('-Z','Y').to_euler()
    front=(0,-3,28);rear=(0,22,14)
    if system=='gba':front=(0,-15,25);rear=(0,15,-22)
    if system=='xbox':rear=(0,15,-22)
    if system=='gb':rear=(0,3,-28)
    for view,loc in [('front',front),('rear',rear)]:
        bpy.ops.object.camera_add(location=loc);cam=bpy.context.object
        cam.rotation_euler=(-cam.location).to_track_quat('-Z','Y').to_euler()
        cam.data.type='ORTHO';cam.data.ortho_scale=12.3 if system=='gb' else 12.6
        bpy.context.view_layer.update()
        points=[world_to_camera_view(scene,cam,obj.matrix_world@v.co)
                for obj in scene.objects if obj.type=='MESH' for v in obj.data.vertices]
        lo=Vector((min(p.x for p in points),min(p.y for p in points)))
        hi=Vector((max(p.x for p in points),max(p.y for p in points)))
        midpoint=(lo+hi)/2
        aspect=scene.render.resolution_x/scene.render.resolution_y
        view_width=cam.data.ortho_scale if aspect>=1 else cam.data.ortho_scale*aspect
        view_height=view_width/aspect
        shift=cam.matrix_world.to_quaternion()@Vector(((midpoint.x-.5)*view_width,(midpoint.y-.5)*view_height,0))
        cam.location+=shift
        cam.data.ortho_scale*=max(hi.x-lo.x,hi.y-lo.y)/.82
        bpy.context.view_layer.update()
        scene.camera=cam;scene.render.filepath=str(OUT/(system+'-'+view+'.png'))
        bpy.ops.render.render(write_still=True)
    bpy.context.preferences.filepaths.save_version=0
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(BASE/(system+'-guide.blend')))
