"""Sanitize and render supplied models with fixed camera projections.

Run Blender --background --disable-autoexec --python this_script -- --preview.
Preview mode writes inspection views into local/controller-models-v1/previews.
"""
from pathlib import Path
import json, math, sys
import bpy
from mathutils import Vector, Matrix

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT/'local/controller-models-v1'
OUT = BASE/'previews'
OUT.mkdir(exist_ok=True)
FOLDERS = {'gb':'gameboy-classic', 'gba':'gameboy-advance-sp',
    'ps1':'playstation-1-with-crash-bandicoot-disc',
    'xbox':'microsoft-original-xbox-controller-type-s',
    'xbox360':'xbox-360-controller', 'ps3':'gamepad-sony-dualshock-3',
    'ps2':'playstation-2-controller'}

def bounds(obj):
    points=[obj.matrix_world@Vector(p) for p in obj.bound_box]
    return Vector([min(p[i] for p in points) for i in range(3)]), Vector([max(p[i] for p in points) for i in range(3)])

def textured(name, folder, basecolor, normal=None):
    m=bpy.data.materials.new(name);m.use_nodes=True
    bsdf=m.node_tree.nodes.get('Principled BSDF')
    bsdf.inputs['Roughness'].default_value=.5
    for fname,slot in [(basecolor,'Base Color'),(normal,'Normal')]:
        if fname is None: continue
        im=bpy.data.images.load(str(BASE/folder/'textures'/fname))
        node=m.node_tree.nodes.new('ShaderNodeTexImage');node.image=im
        if slot=='Normal':
            im.colorspace_settings.name='Non-Color'
            normal_node=m.node_tree.nodes.new('ShaderNodeNormalMap')
            m.node_tree.links.new(node.outputs['Color'],normal_node.inputs['Color'])
            m.node_tree.links.new(normal_node.outputs['Normal'],bsdf.inputs[slot])
        else:m.node_tree.links.new(node.outputs['Color'],bsdf.inputs[slot])
    return m

for system,folder in FOLDERS.items():
    if '--only' in sys.argv and system != sys.argv[sys.argv.index('--only')+1]:continue
    bpy.ops.wm.open_mainfile(filepath=str(BASE/(system+'-import.blend')),use_scripts=False)
    scene=bpy.context.scene
    if system=='gba':scene.frame_set(0)
    objects=[o for o in scene.objects if o.type in ('MESH','CURVE','FONT')]
    # Keep only the controller in the PS1 scene: its parts are separate meshes
    # located in front of the console. Omit the cable/connector and brand lettering.
    if system=='ps1':
        objects=[o for o in objects if bounds(o)[1].y < -.17 and not o.name.startswith('typeMesh')
                 and o.name not in ('polySurface589','polySurface590')]
    matrices={o.name:o.matrix_world.copy() for o in objects}
    for o in objects:
        o.parent=None;o.matrix_world=matrices[o.name];o.animation_data_clear()
        for constraint in list(o.constraints):o.constraints.remove(constraint)
    for o in list(bpy.data.objects):
        if o not in objects:bpy.data.objects.remove(o,do_unlink=True)
    for t in list(bpy.data.texts):bpy.data.texts.remove(t)
    # Only rebind textures supplied in these archives; ignore author-local paths.
    replacements={'x_basecolor':'Basecolor.png','x_metal':'x_metal.png',
                  'x_Normal':'x_Normal.png','x_roughness':'x_roughness.png',
                  'x_specular':'x_specular.png','x_subsurface':'Subsurface.png'}
    for im in list(bpy.data.images):
        candidates=[BASE/folder/'textures'/replacements.get(im.name,im.name),
                    BASE/folder/'textures'/Path(im.filepath.replace('\\','/')).name,
                    BASE/folder/'source'/Path(im.filepath.replace('\\','/')).name]
        path=next((p for p in candidates if p.is_file()),None)
        if path and im.source!='MOVIE':im.filepath=str(path);im.reload()
        elif not im.packed_file:bpy.data.images.remove(im)
    if system in ('gb','ps3'):
        mat=textured('Supplied texture',folder,
                     'DefaultMaterial_Albedo.png' if system=='gb' else 'GamePad_BaseColor.png',
                     'DefaultMaterial_Normal.png' if system=='gb' else 'GamePad_Normal.png')
        for obj in objects:obj.data.materials.clear();obj.data.materials.append(mat)
    if system=='xbox360':
        mat=textured('Supplied texture',folder,'Basecolor.png','x_Normal.png')
        for obj in objects:obj.data.materials[0]=mat
    if system=='gba':
        for mat in bpy.data.materials:
            if not mat.use_nodes:continue
            bsdf=mat.node_tree.nodes.get('Principled BSDF')
            if not bsdf:continue
            for node in list(mat.node_tree.nodes):
                if node.type=='TEX_IMAGE':mat.node_tree.nodes.remove(node)
            bsdf.inputs['Base Color'].default_value=(.025,.03,.035,1) if 'Screen' in mat.name else (.48,.5,.54,1)
            path=BASE/folder/'textures'/(mat.name+'_albedo.jpg')
            if path.is_file() and not any(s in mat.name for s in ('Screen','TEXT','Cover')):
                node=mat.node_tree.nodes.new('ShaderNodeTexImage');node.image=bpy.data.images.load(str(path))
                mat.node_tree.links.new(node.outputs['Color'],bsdf.inputs['Base Color'])
            bsdf.inputs['Roughness'].default_value=.42
    bpy.context.view_layer.update()
    lo=Vector([min(bounds(o)[0][i] for o in objects) for i in range(3)])
    hi=Vector([max(bounds(o)[1][i] for o in objects) for i in range(3)])
    transform=Matrix.Scale(10/max(hi-lo),4)@Matrix.Translation(-(lo+hi)/2)
    for o in objects:o.matrix_world=transform@o.matrix_world
    bpy.context.view_layer.update()
    (BASE/(system+'-normalized.json')).write_text(json.dumps([
        dict(name=o.name,min=list(bounds(o)[0]),max=list(bounds(o)[1])) for o in objects],indent=2),encoding='utf-8')
    scene.render.engine='CYCLES';scene.cycles.samples=8;scene.cycles.use_denoising=True
    scene.render.resolution_x=400;scene.render.resolution_y=400;scene.render.resolution_percentage=100
    scene.render.image_settings.file_format='PNG';scene.render.image_settings.color_mode='RGBA';scene.render.film_transparent=True
    scene.world=bpy.data.worlds.new('Guide studio');scene.world.use_nodes=True
    scene.world.node_tree.nodes['Background'].inputs[1].default_value=.5
    scene.view_settings.view_transform='AgX'
    for loc in [(-10,-10,12),(10,10,-12),(10,-8,8),(-10,8,-8)]:
        bpy.ops.object.light_add(type='AREA',location=loc);lamp=bpy.context.object
        lamp.data.energy=1000;lamp.data.shape='DISK';lamp.data.size=8
        lamp.rotation_euler=(-lamp.location).to_track_quat('-Z','Y').to_euler()
    for view,loc in [('px',(25,0,0)),('nx',(-25,0,0)),('py',(0,25,0)),('ny',(0,-25,0)),('pz',(0,0,25)),('nz',(0,0,-25))]:
        bpy.ops.object.camera_add(location=loc);cam=bpy.context.object
        cam.rotation_euler=(-cam.location).to_track_quat('-Z','Y').to_euler();cam.data.type='ORTHO';cam.data.ortho_scale=12
        scene.camera=cam;scene.render.filepath=str(OUT/(system+'-'+view+'.png'))
        bpy.ops.render.render(write_still=True)
    bpy.context.preferences.filepaths.save_version=0
    bpy.ops.file.pack_all()
    bpy.ops.wm.save_as_mainfile(filepath=str(BASE/(system+'-clean.blend')))
