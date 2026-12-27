Blender
Best way: a Python script without a window. For exact parts FreeCAD is better.
    use expert {"program":"Blender","script":"import bpy\nbpy.ops.object.select_all(action='SELECT')\nbpy.ops.object.delete()\nbpy.ops.mesh.primitive_uv_sphere_add(radius=1, segments=64, ring_count=32)\nbpy.ops.object.shade_smooth()\nbpy.ops.export_scene.gltf(filepath='ball.glb')"}
Work on a file of the user, and save a copy:
    use expert {"program":"Blender","file":"C:\\work\\room.blend","script":"import bpy\nprint([o.name for o in bpy.data.objects])\nbpy.ops.wm.save_as_mainfile(filepath='room-2.blend', copy=True)"}
- A new file starts with a cube, a camera and a light. Delete the cube.
- Colours go on the shader: mat.use_nodes = True, then the node with n.type == 'BSDF_PRINCIPLED', input 'Base Color'. Find nodes by type, because names depend on the language.
- Prefer data over operators: bpy.data.objects.new(...) and collection.objects.link(o). Operators need the right active object.
- Render: scene.render.filepath, resolution, then bpy.ops.render.render(write_still=True). Try a small size with few samples first.
- STL in mm: bpy.ops.wm.stl_export(filepath='part.stl', export_selected_objects=True).
Traps:
- A picture is black: no light, or the camera looks elsewhere. Point it with (target - cam.location).to_track_quat('-Z', 'Y').to_euler().
- Set the scale to 1 before bevels and export: bpy.ops.object.transform_apply(scale=True).
- Names get .001 when they exist already. Keep the object that the call gives you.
- Without a window only Cycles always works.
In the open window of the user this tool does not work. Say so instead of clicking through menus.
Check: render a picture and look at it. For parts use measure on the STL.
