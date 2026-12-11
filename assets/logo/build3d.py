# Rebuilds the Archival logo cube with a double-ended arrow tunnel in place of the A.
# blender -b --factory-startup logo.blend --python build3d.py -- <out dir>
import bpy, bmesh, sys, math
from mathutils import Vector

out = sys.argv[sys.argv.index("--") + 1]
sc = bpy.context.scene
back, front = bpy.data.objects["logo-back"], bpy.data.objects["logo-front"]
teal, purple = bpy.data.materials["logoTeal"], bpy.data.materials["logoPurple"]

LO, HI = Vector((-0.84, -0.881, -0.84)), Vector((0.84, 0.799, 0.84))
CENTER = (LO + HI) / 2

SURFACE_UV, WALL_UV = (0.578, 0.449), (0.277, 0.795)

def rounded(points, radius=0.04, steps=6):
    out = []
    for i, p in enumerate(points):
        p, a, b = Vector(p), Vector(points[i - 1]), Vector(points[(i + 1) % len(points)])
        da, db = (a - p).normalized(), (b - p).normalized()
        cut = radius / math.tan(da.angle(db) / 2)
        start, end = p + da * cut, p + db * cut
        for k in range(steps + 1):
            t = k / steps
            out.append(tuple((1 - t) ** 2 * start + 2 * t * (1 - t) * p + t ** 2 * end))
    return out

def arrow(length=1.16, shaft=0.12, head=0.33, head_len=0.38):
    a = length / 2
    return rounded([(-a, 0), (-a + head_len, -head), (-a + head_len, -shaft), (a - head_len, -shaft), (a - head_len, -head),
                    (a, 0), (a - head_len, head), (a - head_len, shaft), (-a + head_len, shaft), (-a + head_len, head)])

def prism(name, outline, z=2.0, uv=None):
    bm = bmesh.new()
    face = bm.faces.new([bm.verts.new((x + CENTER.x, y + CENTER.y, -z)) for x, y in outline])
    ext = bmesh.ops.extrude_face_region(bm, geom=[face])
    bmesh.ops.translate(bm, verts=[v for v in ext["geom"] if isinstance(v, bmesh.types.BMVert)], vec=(0, 0, 2 * z))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    layer = bm.loops.layers.uv.new("UVMap")
    for f in bm.faces:
        for l in f.loops:
            l[layer].uv = uv
    me = bpy.data.meshes.new(name); bm.to_mesh(me); bm.free()
    return me

def cube():
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    for v in bm.verts:
        v.co = Vector((v.co.x * (HI.x - LO.x), v.co.y * (HI.y - LO.y), v.co.z * (HI.z - LO.z))) + CENTER
    layer = bm.loops.layers.uv.new("UVMap")
    for f in bm.faces:
        for l in f.loops:
            l[layer].uv = SURFACE_UV
    me = bpy.data.meshes.new("archival-sync-cube"); bm.to_mesh(me); bm.free()
    me.use_auto_smooth = True
    return me

def applied(obj):
    return bpy.data.meshes.new_from_object(obj.evaluated_get(bpy.context.evaluated_depsgraph_get()))

def temp(name, mesh):
    o = bpy.data.objects.new(name, mesh); sc.collection.objects.link(o); return o

cutter = temp("arrow-cutter", prism("arrow", arrow(), uv=WALL_UV))
body = temp("body", cube())
cut = body.modifiers.new("arrow", 'BOOLEAN'); cut.operation = 'DIFFERENCE'; cut.object = cutter; cut.solver = 'EXACT'
bevel = body.modifiers.new("bevel", 'BEVEL'); bevel.limit_method = 'ANGLE'; bevel.angle_limit = math.radians(40)
bevel.width = 0.035; bevel.segments = 6
mesh = applied(body); mesh.name = "archival-sync-logo"
mesh.use_auto_smooth = True; mesh.auto_smooth_angle = math.radians(40)
for p in mesh.polygons: p.use_smooth = p.area < 0.03
for o in (cutter, body): bpy.data.objects.remove(o)

def split_line(y):
    return -0.02 + 0.4464 * (y - CENTER.y)

mask = temp("sync-mask", prism("sync-mask", [(split_line(1.5), 1.5 - CENTER.y), (-3, 1.5 - CENTER.y), (-3, -1.5 - CENTER.y), (split_line(-1.5), -1.5 - CENTER.y)], uv=SURFACE_UV))
mask.parent = front.parent; mask.matrix_parent_inverse = front.matrix_parent_inverse.copy()
mask.location, mask.rotation_euler, mask.scale = front.location, front.rotation_euler, front.scale
mask.hide_render = True

def dress(obj, material):
    obj.data = mesh.copy(); obj.data.materials.clear(); obj.data.materials.append(material)

dress(back, teal); dress(front, purple)
for o, operation in ((front, 'DIFFERENCE'), (back, 'INTERSECT')):
    o.animation_data_clear()
    for m in list(o.modifiers): o.modifiers.remove(m)
    m = o.modifiers.new("split", 'BOOLEAN'); m.operation = operation; m.object = mask; m.solver = 'EXACT'
back.location, back.rotation_euler, back.scale = front.location, front.rotation_euler, (1, 1, 0.96)
sc.frame_set(1)
for o in bpy.data.objects:
    if o.name in ("logo-export", "Retopo_logo-export", "mask"):
        bpy.data.objects.remove(o)

sc.render.image_settings.file_format = 'PNG'; sc.render.image_settings.color_mode = 'RGBA'
sc.render.film_transparent = True
sc.render.resolution_x = sc.render.resolution_y = 1600; sc.render.resolution_percentage = 100
for name, shadow in (("archival-sync-3d-shadow", True), ("archival-sync-3d", False)):
    bpy.data.objects["shadows-evee"].hide_render = not shadow
    sc.render.filepath = f"{out}/{name}.png"
    bpy.ops.render.render(write_still=True)
bpy.data.objects["shadows-evee"].hide_render = False
bpy.ops.file.pack_all()
bpy.ops.wm.save_as_mainfile(filepath=f"{out}/archival-sync-logo.blend")
print("UV", tuple(SURFACE_UV), tuple(WALL_UV), "polys", len(mesh.polygons), flush=True)
