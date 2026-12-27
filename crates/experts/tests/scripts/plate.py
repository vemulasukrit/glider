# A NEMA 17 motor plate, 60 x 60 x 6 mm, in several versions from one start of Blender.
import bpy, bmesh, math

def solid(name, *blocks):
    bm = bmesh.new()
    for outline, z0, z1 in blocks:
        low = [bm.verts.new((x, y, z0)) for x, y in outline]
        top = [bm.verts.new((x, y, z1)) for x, y in outline]
        bm.faces.new(low[::-1])
        bm.faces.new(top)
        for i in range(len(outline)):
            j = (i + 1) % len(outline)
            bm.faces.new((low[i], low[j], top[j], top[i]))
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    thing = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(thing)
    return thing

def circle(x, y, d, sides):
    return [(x + d / 2 * math.cos(math.tau * i / sides), y + d / 2 * math.sin(math.tau * i / sides)) for i in range(sides)]

def rounded(width, r, sides):
    half, out = width / 2 - r, []
    for q, (sx, sy) in enumerate([(1, 1), (-1, 1), (-1, -1), (1, -1)]):
        for i in range(sides + 1):
            a = math.pi / 2 * (q + i / sides)
            out.append((sx * half + r * math.cos(a), sy * half + r * math.sin(a)))
    return out

def plate(name, sides, thick=6, bore=22.5, holes=((15.5, 15.5), (-15.5, 15.5), (-15.5, -15.5), (15.5, -15.5)), floor=None):
    for thing in list(bpy.data.objects):
        bpy.data.objects.remove(thing)
    part = solid(name, (rounded(60, 5, max(sides // 4, 4)), 0, thick))
    cuts = [(0, 0, bore, -1)] + [(x, y, 3.4, -1) for x, y in holes]
    if floor is not None:
        cuts[-1] = (*holes[-1], 3.4, floor)
    # All cutters in one mesh and one cut. With one cut each, Blender would do the
    # remaining ones all over again after every single one.
    cutter = solid('cutter', *((circle(x, y, d, sides), z, thick + 1) for x, y, d, z in cuts))
    cut = part.modifiers.new('cut', 'BOOLEAN')
    cut.operation, cut.solver, cut.object = 'DIFFERENCE', 'EXACT', cutter
    bpy.context.view_layer.objects.active = part
    bpy.ops.object.modifier_apply(modifier=cut.name)
    for thing in bpy.data.objects:
        thing.select_set(thing == part)
    bpy.ops.wm.stl_export(filepath=name + '.stl', export_selected_objects=True)
    print(name, 'is ready')

plate('right', 256)
plate('coarse', 32)
plate('fine', 512)
# Every fault here is one that a person would not see on the screen.
plate('wrong', 256, thick=5.9, bore=22.4, holes=((15.5, 15.5), (-15.5, 15.8), (-15.5, -15.5), (15.5, -15.5)), floor=0.5)
