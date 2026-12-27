def _solid(name, rings):
    """A closed body from outlines with equally many corners, one above the other."""
    import bpy, bmesh
    bm = bmesh.new()
    rows = [[bm.verts.new(p) for p in ring] for ring in rings]
    bm.faces.new(rows[0][::-1])
    bm.faces.new(rows[-1])
    for low, top in zip(rows, rows[1:]):
        for i in range(len(low)):
            j = (i + 1) % len(low)
            bm.faces.new((low[i], low[j], top[j], top[i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    body = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(body)
    return body

def rod(d, z0, z1, x=0, y=0, top=None, sides=256):
    """A cylinder with the diameter d from z0 to z1, or a cone if the top has another diameter."""
    import math
    def ring(d, z):
        return [(x + d / 2 * math.cos(math.tau * i / sides), y + d / 2 * math.sin(math.tau * i / sides), z) for i in range(sides)]
    return _solid('rod', [ring(d, z0), ring(d if top is None else top, z1)])

def block(w, l, z0, z1, x=0, y=0, r=0):
    """A box with the middle at x, y. r rounds its four upright edges."""
    import math
    corners = [(w / 2, l / 2), (-w / 2, l / 2), (-w / 2, -l / 2), (w / 2, -l / 2)]
    if r:
        corners = [(math.copysign(abs(cx) - r, cx) + r * math.cos(a), math.copysign(abs(cy) - r, cy) + r * math.sin(a))
                   for q, (cx, cy) in enumerate(corners) for a in [math.pi / 2 * (q + i / 64) for i in range(65)]]
    return _solid('block', [[(x + cx, y + cy, z) for cx, cy in corners] for z in (z0, z1)])

def _join(how, body, others):
    import bpy
    for other in others:
        m = body.modifiers.new(how, 'BOOLEAN')
        m.operation, m.solver, m.object = how, 'EXACT', other
        bpy.context.view_layer.update()
        mesh = bpy.data.meshes.new_from_object(body.evaluated_get(bpy.context.evaluated_depsgraph_get()))
        body.modifiers.remove(m)
        body.data = mesh
        bpy.data.objects.remove(other, do_unlink=True)
    return body

def fuse(body, *others):
    return _join('UNION', body, others)

def cut(body, *others):
    return _join('DIFFERENCE', body, others)

def save(body, file):
    """An STL in mm."""
    import bpy
    bpy.context.view_layer.update()
    for o in bpy.context.scene.objects:
        o.select_set(o == body)
    bpy.context.view_layer.objects.active = body
    bpy.ops.wm.stl_export(filepath=file, export_selected_objects=True, global_scale=1)

def photo(file, *things, color=(0.36, 0.38, 0.41), metal=1.0, rough=0.3, turn=35, tilt=28, wide=1280, high=960):
    """A product shot: soft lights, a floor without an end, the camera set so that everything fits."""
    import bpy, math
    from mathutils import Vector
    scene = bpy.context.scene
    for o in [o for o in scene.objects if o.type in ('CAMERA', 'LIGHT') or o.name.startswith('studio ')]:
        bpy.data.objects.remove(o, do_unlink=True)
    things = things or [o for o in scene.objects if o.type in ('MESH', 'CURVE', 'SURFACE', 'FONT') and not o.hide_render]
    bpy.context.view_layer.update()
    corners = [o.matrix_world @ Vector(c) for o in things for c in o.bound_box]
    low = Vector([min(c[i] for c in corners) for i in range(3)])
    top = Vector([max(c[i] for c in corners) for i in range(3)])
    middle, size = (low + top) / 2, (top - low).length

    def paint(name, tint, metallic, roughness):
        m = bpy.data.materials.new(name)
        m.use_nodes = True
        p = next(n for n in m.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
        for key, value in (('Base Color', (*tint, 1)), ('Metallic', metallic), ('Roughness', roughness)):
            p.inputs[key].default_value = value
        return m

    for o in things:
        if o.type == 'MESH' and not any(m and m.use_nodes for m in o.data.materials):
            o.data.materials.clear()
            o.data.materials.append(paint('studio part', color, metal, rough))
        if o.type == 'MESH':
            # Round sides look round, edges stay sharp. The shape itself does not change.
            o.data.shade_smooth()
            o.data.set_sharp_from_angle(angle=math.radians(30))
    # Floor and wall in one sweep, so that there is no line behind the part.
    away = Vector((math.sin(math.radians(turn)), -math.cos(math.radians(turn)), 0))
    side = Vector((-away.y, away.x, 0))
    line = [(3 * size, 0)] + [(-2.5 * size - 1.5 * size * math.sin(a), 1.5 * size * (1 - math.cos(a))) for a in [math.pi / 2 * i / 24 for i in range(25)]] + [(-4 * size, 9 * size)]
    base = Vector((middle.x, middle.y, low.z - size * 0.0005))
    points = [base + away * d + Vector((0, 0, h)) + side * s * size * 12 for d, h in line for s in (-1, 1)]
    sweep = bpy.data.meshes.new('studio floor')
    sweep.from_pydata(points, [], [(2 * i, 2 * i + 1, 2 * i + 3, 2 * i + 2) for i in range(len(line) - 1)])
    sweep.shade_smooth()
    sweep.materials.append(paint('studio floor', (0.88, 0.88, 0.88), 0.0, 0.8))
    floor = bpy.data.objects.new('studio floor', sweep)
    scene.collection.objects.link(floor)

    def aimed(name, data, place):
        o = bpy.data.objects.new(name, data)
        scene.collection.objects.link(o)
        o.location = place
        o.rotation_euler = (middle - place).to_track_quat('-Z', 'Y').to_euler()
        return o

    # A large soft light from the left, a weaker one from the right, a bright edge from behind.
    for name, d, s, h, width, power in (('key', 1.0, -1.5, 1.7, 1.2, 30), ('fill', 1.4, 1.8, 0.8, 1.6, 6), ('rim', -1.6, 0.6, 1.9, 1.0, 30)):
        lamp = bpy.data.lights.new('studio ' + name, 'AREA')
        lamp.size, lamp.energy = width * size, power * size * size
        aimed('studio ' + name, lamp, middle + (away * d + side * s + Vector((0, 0, h))) * size)
    world = scene.world or bpy.data.worlds.new('studio')
    scene.world = world
    world.use_nodes = True
    back = next((n for n in world.node_tree.nodes if n.type == 'BACKGROUND'), None)
    if back:
        back.inputs[0].default_value, back.inputs[1].default_value = (0.9, 0.93, 1, 1), 0.45
    lens = bpy.data.cameras.new('studio camera')
    lens.lens, lens.clip_start, lens.clip_end = 70, size / 100, size * 100
    a = math.radians(tilt)
    eye = aimed('studio camera', lens, middle + (away * math.cos(a) + Vector((0, 0, math.sin(a)))) * size * 3)
    scene.camera = eye
    render = scene.render
    render.resolution_x, render.resolution_y, render.resolution_percentage = wide, high, 100
    bpy.context.view_layer.update()
    place, _ = eye.camera_fit_coords(bpy.context.evaluated_depsgraph_get(), [v for c in corners for v in c])
    eye.location = middle + (Vector(place) - middle) * 1.22
    # The graphics chip needs seconds for this, exact light would need minutes.
    render.engine = 'BLENDER_EEVEE_NEXT'
    scene.eevee.taa_render_samples = 48
    scene.eevee.use_raytracing = True
    scene.eevee.ray_tracing_options.resolution_scale = '1'
    scene.view_settings.view_transform = 'AgX'
    scene.view_settings.look = 'AgX - Medium High Contrast'
    render.image_settings.file_format = 'PNG'
    render.filepath = file if file.startswith('/') or ':' in file else bpy.path.abspath('//' + file) if bpy.data.filepath else __import__('os').path.abspath(file)
    bpy.ops.render.render(write_still=True)
    print('photo', file)
