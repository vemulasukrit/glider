FreeCAD
Best way: a Python script without a window. It makes exact solids in mm.
    use expert {"program":"FreeCAD","script":"import FreeCAD as App, Part, Mesh, MeshPart\nplate = Part.makeBox(60, 60, 6)\nhole = Part.makeCylinder(4, 8, App.Vector(30, 30, -1))\npart = plate.cut(hole)\nprint(part.isValid(), part.Volume)\npart.exportStep('part.step')\nMeshPart.meshFromShape(Shape=part, LinearDeflection=0.005, AngularDeflection=0.05).write('part.stl')"}
Then always measure, with every number that the user gave:
    use measure {"file":"part.stl","want":[{"size":[60,60,6],"bodies":1,"through_holes":1}]}
- Write all sizes as names at the top of the script. A change is then one number.
- Order: outer shape, fuse, cut, and round edges last.
- Pick edges for makeFillet by where they are, never by number: [e for e in part.Edges if abs(e.BoundBox.ZLength - 6) < 1e-6].
Traps:
- makeCylinder takes the radius. People say the diameter.
- A cutter that ends exactly in the wall leaves a skin. Let it stick out by 1 mm on both sides.
- A fillet as large as the wall fails. Try a smaller one before you change the shape.
- No FreeCADGui: there is no window.
- cut and fuse give a new shape. Keep the result.
- Holes for screws need room: M3 3.4 mm, M4 4.5 mm, M5 5.5 mm.
Show the result to the user: open the .step file, or make an FCStd with doc.addObject("Part::Feature", "Part").Shape = part.
Check: isValid() is True, one solid (len(part.Solids) == 1), and measure agrees with every size.
