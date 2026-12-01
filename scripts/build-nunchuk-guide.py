"""Original unbranded Nunchuk study based on the user's still and turntable.
Run installed Blender --background --disable-autoexec --python this_script.
No downloaded meshes, textures or scripts are used. Units are proportional,
not manufacturing dimensions. Existing console guide assets are preserved.
"""
import bpy, math, os, json
from mathutils import Vector
from bpy_extras.object_utils import world_to_camera_view
ROOT=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT=os.path.join(ROOT,'resources','controller-guides')
bpy.ops.wm.read_factory_settings(use_empty=True)
scene=bpy.context.scene

def mat(name,color,roughness):
    m=bpy.data.materials.new(name);m.diffuse_color=(*color,1);m.use_nodes=True
    bs=m.node_tree.nodes.get('Principled BSDF');bs.inputs['Base Color'].default_value=(*color,1);bs.inputs['Roughness'].default_value=roughness
    return m
shell=mat('Warm white molded ABS',(.79,.81,.80),.28)
button=mat('Pale gray button plastic',(.56,.60,.59),.34)
rubber=mat('Matte stick rubber',(.36,.39,.39),.72)
seam=mat('Subtle shell parting line',(.21,.25,.25),.6)
cord=mat('Soft cable jacket',(.61,.63,.62),.65)

def finish(obj,name,material):
    obj.name=name;obj.data.materials.append(material)
    if obj.type=='MESH':
        for p in obj.data.polygons:p.use_smooth=True
    return obj

# Elliptical cross-sections preserve the long curved grip and shallow finger neck.
# z, width radius, depth radius, center depth
rings=[(-5.25,.04,.05,.55),(-5.12,.55,.50,.58),(-4.8,1.02,.91,.60),
       (-4.2,1.28,1.12,.64),(-3.2,1.41,1.20,.65),(-2,1.44,1.18,.58),
       (-.7,1.46,1.14,.45),(.5,1.49,1.14,.23),(1.4,1.61,1.28,-.05),
       (2.25,1.80,1.59,-.38),(3.05,1.93,1.75,-.44),(3.8,1.89,1.69,-.36),
       (4.4,1.64,1.45,-.24),(4.9,1.20,1.05,-.10),(5.12,.60,.53,-.03),(5.2,.04,.04,0)]
verts=[];faces=[];n=64
for z,rx,ry,cy in rings:
    for j in range(n):
        a=2*math.pi*j/n;verts.append((rx*math.cos(a),cy+ry*math.sin(a),z))
for i in range(len(rings)-1):
    for j in range(n):a=i*n+j;b=i*n+(j+1)%n;faces.append((a,b,b+n,a+n))
faces.extend([tuple(reversed(range(n))),tuple(range((len(rings)-1)*n,len(rings)*n))])
mesh=bpy.data.meshes.new('Smooth loft shell');mesh.from_pydata(verts,[],faces);mesh.update()
body=bpy.data.objects.new('Curved palm grip',mesh);scene.collection.objects.link(body);finish(body,body.name,shell)
sub=body.modifiers.new('Molded surface','SUBSURF');sub.levels=2;sub.render_levels=3

def tube(name,points,radius,material):
    curve=bpy.data.curves.new(name,'CURVE');curve.dimensions='3D';curve.resolution_u=20;curve.bevel_depth=radius;curve.bevel_resolution=4
    spl=curve.splines.new('BEZIER');spl.bezier_points.add(len(points)-1)
    for p,co in zip(spl.bezier_points,points):p.co=co;p.handle_left_type='AUTO';p.handle_right_type='AUTO'
    o=bpy.data.objects.new(name,curve);scene.collection.objects.link(o);finish(o,name,material);return o

# Seam runs down each side, as shown by both sides of the turntable.
for side in [-1,1]:
    curve=bpy.data.curves.new('Shell parting seam','CURVE');curve.dimensions='3D';curve.resolution_u=24;curve.bevel_depth=.013;curve.bevel_resolution=3
    spl=curve.splines.new('NURBS');spl.points.add(len(rings)-1)
    for p,(z,rx,ry,cy) in zip(spl.points,rings):p.co=(side*rx*1.002,cy,z,1)
    spl.order_u=4;spl.use_endpoint_u=True
    o=bpy.data.objects.new('Shell seam '+str(side),curve);scene.collection.objects.link(o);finish(o,o.name,seam)

def rounded(name,center,scale,normal,material):
    bpy.ops.mesh.primitive_uv_sphere_add(segments=48,ring_count=24,location=center)
    o=bpy.context.object;o.scale=scale;o.rotation_euler=Vector(normal).to_track_quat('Z','Y').to_euler();return finish(o,name,material)

def cylinder(name,center,radius,depth,normal,material,vertices=64,bevel=.06):
    bpy.ops.mesh.primitive_cylinder_add(vertices=vertices,radius=radius,depth=depth,location=center)
    o=bpy.context.object;o.rotation_euler=Vector(normal).to_track_quat('Z','Y').to_euler()
    b=o.modifiers.new('Rounded molded edge','BEVEL');b.width=bevel;b.segments=4
    o.modifiers.new('Surface normals','WEIGHTED_NORMAL');return finish(o,name,material)

# Small upper C and broad lower Z face the index finger, opposite the stick.
c=Vector((0,-1.79,4.24));cn=Vector((0,-.85,.53)).normalized()
rounded('C recess',c,(.67,.40,.15),cn,seam)
rounded('C button',c+cn*.09,(.61,.35,.19),cn,button)
z=Vector((0,-2.05,3.15));zn=Vector((0,-.98,.18)).normalized()
def trigger(name,center,width,height,depth,material):
    # A rounded trapezoid: wide finger pad, narrower upper edge, rather than a round button.
    points=[(-width*.72,height),(width*.72,height),(width,height*.15),(width*.78,-height),(-width*.78,-height),(-width,height*.15)]
    q=zn.to_track_quat('Z','Y');v=[tuple(center+q@Vector((x,y,h))) for h in [-depth,depth] for x,y in points]
    f=[tuple(reversed(range(6))),tuple(range(6,12))]+[(i,(i+1)%6,(i+1)%6+6,i+6) for i in range(6)]
    mesh=bpy.data.meshes.new(name);mesh.from_pydata(v,[],f);mesh.update();o=bpy.data.objects.new(name,mesh);scene.collection.objects.link(o);finish(o,name,material)
    mod=o.modifiers.new('Rounded finger edges','BEVEL');mod.width=.19;mod.segments=6;o.modifiers.new('Molded normals','WEIGHTED_NORMAL')
trigger('Z recess',z,1.13,.82,.16,seam)
trigger('Z trigger',z+zn*.17,1.05,.76,.23,button)

# Octagonal gate, pivot cup, stem and concave rubber cap.
base=Vector((0,1.18,3.60));axis=Vector((0,.90,.435)).normalized()
cylinder('Octagonal stick socket',base,1.13,.13,axis,seam,8,.075)
rounded('Stick pivot cup',base+axis*.08,(.91,.91,.32),axis,button)
cylinder('Stick stem',base+axis*.48,.39,.68,axis,shell)
cap=base+axis*.88
# Revolved cap profile: low center, softly raised rim.
profile=[(0,.02),(.45,.025),(.73,.08),(.87,.16),(.91,.12),(.91,-.09),(.79,-.19),(.43,-.23),(0,-.23)]
v=[];f=[];rot=axis.to_track_quat('Z','Y')
for r,h in profile:
    for j in range(64):v.append(tuple(cap+rot@Vector((r*math.cos(2*math.pi*j/64),r*math.sin(2*math.pi*j/64),h))))
for i in range(len(profile)-1):
    for j in range(64):a=i*64+j;b=i*64+(j+1)%64;f.append((a,b,b+64,a+64))
m=bpy.data.meshes.new('Revolved concave cap');m.from_pydata(v,[],f);m.update();o=bpy.data.objects.new('Thumbstick rubber cap',m);scene.collection.objects.link(o);finish(o,o.name,rubber)
sub=o.modifiers.new('Soft cap rim','SUBSURF');sub.levels=2
for r in [.69,.77]:
    pts=[tuple(cap+rot@Vector((r*math.cos(2*math.pi*j/64),r*math.sin(2*math.pi*j/64),.09))) for j in range(65)]
    tube('Rubber grip ring',pts,.011,rubber)

for k in range(5):cylinder('Cable strain relief '+str(k),(0,.55,-5.25-k*.16),.26-k*.024,.20,(0,0,1),cord,32,.035)
tube('Cable tail',[(0,.55,-5.95),(0,.53,-6.45),(.08,.49,-7.0),(.20,.44,-7.45)],.085,cord)

scene.render.engine='CYCLES';scene.cycles.samples=48;scene.cycles.use_denoising=True
scene.render.resolution_x=600;scene.render.resolution_y=800;scene.render.resolution_percentage=100
scene.render.image_settings.file_format='PNG';scene.render.image_settings.color_mode='RGBA';scene.render.film_transparent=True
scene.world=bpy.data.worlds.new('Soft studio');scene.world.use_nodes=True;scene.world.node_tree.nodes['Background'].inputs[1].default_value=.38
scene.view_settings.view_transform='AgX';scene.view_settings.look='AgX - Medium High Contrast'
target=Vector((0,0,-.65))
for loc,power,size in [((6,-8,13),1500,7),((-6,2,7),1000,8),((4,8,3),1200,6)]:
    bpy.ops.object.light_add(type='AREA',location=loc);o=bpy.context.object;o.data.energy=power;o.data.shape='DISK';o.data.size=size;o.rotation_euler=(target-o.location).to_track_quat('-Z','Y').to_euler()
anchors={}
for view,loc,points in [('front',(18,-14,8),{'c':c+cn*.28,'z':z+zn*.44}),('rear',(10,20,11),{'up':cap,'down':cap,'left':cap,'right':cap,'stick':cap,'shake':Vector((1.2,.5,-1))})]:
    bpy.ops.object.camera_add(location=loc);cam=bpy.context.object;cam.name='Guide '+view;cam.rotation_euler=(target-cam.location).to_track_quat('-Z','Y').to_euler();cam.data.type='ORTHO';cam.data.ortho_scale=15;scene.camera=cam
    bpy.context.view_layer.update()
    for key,pt in points.items():p=world_to_camera_view(scene,cam,pt);anchors[key]={'view':view,'x':p.x,'y':1-p.y}
    scene.render.filepath=os.path.join(OUT,'nunchuk-'+view+'.png');bpy.ops.render.render(write_still=True)
path=os.path.join(OUT,'anchors.json')
with open(path) as f:data=json.load(f)
data['nunchuk']=anchors
with open(path,'w') as f:json.dump(data,f,indent=2)
bpy.context.preferences.filepaths.save_version=0
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT,'nunchuk.blend'))
