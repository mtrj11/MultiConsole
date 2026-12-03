"""Import the scanned, user-supplied 1.0 controller models without running scripts.

Run with Blender --background --disable-autoexec --python this_script.
Inputs live in local/controller-models-v1; generated inspection files stay there.
"""
from pathlib import Path
import json
import bpy
from mathutils import Vector

BASE = Path(__file__).resolve().parents[1] / 'local/controller-models-v1'
INPUTS = {
    'gb': ('gameboy-classic', 'source/GameBoy_low_01_Fbx.fbx'),
    'gba': ('gameboy-advance-sp', 'source/Nintendo_GameBoy_Advance_SP_PokemonRuby_Anim.blend'),
    'ps1': ('playstation-1-with-crash-bandicoot-disc', 'source/maya2sketchfab.fbx'),
    'xbox': ('microsoft-original-xbox-controller-type-s', 'source/An_Xbox_Controller (1).glb'),
    'xbox360': ('xbox-360-controller', 'source/Exbax.blend'),
    'ps3': ('gamepad-sony-dualshock-3', 'source/GamePad.fbx'),
    'ps2': ('playstation-2-controller', 'source/playstation controller texture 3.obj'),
}

report = {}
for system, (folder, relative) in INPUTS.items():
    path = BASE / folder / relative
    bpy.ops.wm.read_factory_settings(use_empty=True)
    if path.suffix == '.blend':
        bpy.ops.wm.open_mainfile(filepath=str(path), use_scripts=False)
    elif path.suffix == '.fbx':
        bpy.ops.import_scene.fbx(filepath=str(path))
    elif path.suffix == '.glb':
        bpy.ops.import_scene.gltf(filepath=str(path))
    else:
        bpy.ops.wm.obj_import(filepath=str(path), use_split_groups=True)
    objects = []
    for obj in bpy.context.scene.objects:
        if obj.type not in ('MESH', 'CURVE', 'FONT'):
            continue
        points = [obj.matrix_world @ Vector(p) for p in obj.bound_box]
        objects.append(dict(name=obj.name, type=obj.type,
            vertices=len(obj.data.vertices) if obj.type=='MESH' else 0,
            min=[min(p[i] for p in points) for i in range(3)],
            max=[max(p[i] for p in points) for i in range(3)],
            materials=[m.name if m else '' for m in obj.data.materials]))
    report[system] = dict(objects=objects, frame=bpy.context.scene.frame_current,
        images=[dict(name=im.name, path=im.filepath, packed=bool(im.packed_file))
                for im in bpy.data.images])
    for text in list(bpy.data.texts):
        bpy.data.texts.remove(text)
    bpy.context.preferences.filepaths.save_version = 0
    bpy.ops.wm.save_as_mainfile(filepath=str(BASE / (system+'-import.blend')))
(BASE/'inspection.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
