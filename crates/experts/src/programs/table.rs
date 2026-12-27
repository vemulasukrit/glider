//! What is known about each program. 19 of them take scripts, and Autodesk Fusion does not. Every command line was compared with the official
//! documentation named above it (December 2026). What could not be confirmed there was
//! left out and is mentioned as such.

use super::{Com, Program, Script, Way};

const NOTHING: Way = Way { script: Script::WatchedPython, through: &[], arguments: &[], surroundings: &[], shows: "", needs: None, waits_for: "" };

/// The Python inside Blender does not look at PYTHONUNBUFFERED and would keep everything
/// that a script prints until the end.

/// The same, and a few words of our own: exact bodies that join and cut cleanly, and a good picture in one line.
const STUDIO: &str = concat!("import sys, builtins; sys.stdout.reconfigure(line_buffering=True, encoding='utf-8', errors='replace')\n", include_str!("studio.py"), "\nfor f in (rod, block, fuse, cut, save, photo): setattr(builtins, f.__name__, f)\n");

const PYTHON: Script = Script::File { ending: "py", language: "Python" };

pub const PROGRAMS: &[Program] = &[
    // https://github.com/FreeCAD/FreeCAD-documentation/blob/main/wiki/Start_up_and_Configuration.md
    // "Usage: FreeCAD [options] File1 File2 …", console mode "is the default behavior of
    // FreeCADCmd", FREECAD_USER_HOME is the folder for the data of the user.
    Program {
        id: "freecad",
        name: "FreeCAD",
        listed_as: &["FreeCAD"],
        places: &["@/bin/FreeCADCmd.exe", "%ProgramFiles%/FreeCAD*/bin/FreeCADCmd.exe", "%LOCALAPPDATA%/Programs/FreeCAD*/bin/FreeCADCmd.exe"],
        alone: Some(Way { arguments: &[&["{script}"]], surroundings: &[("FREECAD_USER_HOME", "{home}")], ..NOTHING }),
        open: None,
        makes: "STEP, STL, FCStd, DXF, SVG",
        tips: "Best choice for exact parts: true solids in mm. import FreeCAD as App, Part, Mesh, MeshPart. \
               Use Part.makeBox(60,60,6), Part.makeCylinder(r, h, App.Vector(x,y,z)), a.cut(b), a.fuse(b), solid.makeFillet(5, [edges]). \
               Make holes longer than the wall, starting 1 mm outside. Save with solid.exportStep('part.step') and, to be measured, \
               MeshPart.meshFromShape(Shape=solid, LinearDeflection=0.005, AngularDeflection=0.05).write('part.stl'). \
               There is no window: do not import FreeCADGui.",
    },
    // https://en.wikibooks.org/wiki/OpenSCAD_User_Manual/Using_OpenSCAD_in_a_command_line_environment
    // "openscad.com should be called from the command line as a wrapper for openscad.exe".
    Program {
        id: "openscad",
        name: "OpenSCAD",
        listed_as: &["OpenSCAD"],
        places: &["@/openscad.com", "%ProgramFiles%/OpenSCAD*/openscad.com", "%LOCALAPPDATA%/Programs/OpenSCAD*/openscad.com"],
        alone: Some(Way {
            script: Script::File { ending: "scad", language: "OpenSCAD" },
            arguments: &[&["--hardwarnings"], &["-o", "{out}"], &["{script}"]],
            ..NOTHING
        }),
        open: None,
        makes: "STL, OFF, 3MF, DXF, SVG, PNG",
        tips: "Name the files to make in `out`, like [\"part.stl\"]. Units are mm. Circles are polygons with their corners on the circle: set $fn=256 \
               for bores. Cut holes with difference(), and let the cutter stick out by 1 on both sides.",
    },
    // https://docs.blender.org/manual/en/4.2/advanced/command_line/arguments.html (source:
    // projects.blender.org/blender/blender-manual). "Arguments are executed in the order
    // they are given". BLENDER_USER_RESOURCES: "Replace default directory of all user files".
    Program {
        id: "blender",
        name: "Blender",
        listed_as: &["Blender"],
        places: &["@/blender.exe", "%ProgramFiles%/Blender Foundation/Blender */blender.exe"],
        alone: Some(Way {
            script: PYTHON,
            arguments: &[&["--background"], &["--factory-startup"], &["{file}"], &["--offline-mode"], &["--python-exit-code", "1"], &["--python-expr", STUDIO], &["--python", "{script}"]],
            surroundings: &[("BLENDER_USER_RESOURCES", "{home}")],
            ..NOTHING
        }),
        open: None,
        makes: "STL, GLB, FBX, OBJ, BLEND, PNG, MP4",
        tips: "Delete the cube first. `file` may be a .blend. 1 is 1 mm. Ready for exact parts: rod(d, z0, z1, x, y, top=d2), block(w, l, z0, z1, x, y, r=edge), \
               fuse(a, b, ...), cut(a, b, ...), save(a, 'part.stl'); a cutter starts 1 before the wall and ends 1 after it. Never join() bodies that touch: \
               fuse them. For other shapes bmesh, then the same words. bpy.ops need an active object. A picture with light, floor and camera, last: photo('part.png') \
               or photo('part.png', color=(r, g, b), metal=0, rough=0.3, turn=35, tilt=28). It keeps materials that have nodes. Scripts that only build and \
               use plain file names need no question.",
    },
    // https://docs.python.org/3/using/cmdline.html (-X utf8, -u) and https://matplotlib.org/stable/install/environment_variables_faq.html
    // (MPLBACKEND, MPLCONFIGDIR). "matplotlibrc in the current working directory" comes first.
    Program {
        id: "python",
        name: "Python",
        listed_as: &[],
        places: &["%LOCALAPPDATA%/Programs/Python/Python3*/python.exe", "%ProgramFiles%/Python3*/python.exe"],
        alone: Some(Way { script: PYTHON, arguments: &[&["-X", "utf8", "-u"], &["{script}"]], surroundings: &[("MPLBACKEND", "Agg"), ("MPLCONFIGDIR", "{home}")], ..NOTHING }),
        open: None,
        makes: "PNG, SVG and PDF figures, tables, animations as GIF",
        tips: "For science: computed figures, simulations, plots of data, fields, spectra, phase diagrams. numpy and matplotlib if they are installed, perhaps scipy. \
               Compute it for real, never sketch the shape of a curve. Fonts, colours, grid and sharpness are set already: set only figsize, ax.grid(False) on images, labels with units \
               and a short title. plt.savefig('name.png'). Mathematics between $ signs, in r'' strings.",
    },
    // https://docs.kicad.org/10.0/en/cli/cli.html, https://docs.kicad.org/10.0/en/kicad/kicad.html
    // (KICAD_CONFIG_HOME: "Base path of KiCad configuration files") and
    // https://dev-docs.kicad.org/en/apis-and-binding/pcbnew/ (pcbnew works from outside,
    // "deprecated as of KiCad 9.0", planned to go in KiCad 11).
    Program {
        id: "kicad",
        name: "KiCad",
        listed_as: &["KiCad"],
        places: &["@/bin/kicad-cli.exe", "%ProgramFiles%/KiCad/*/bin/kicad-cli.exe", "%LOCALAPPDATA%/Programs/KiCad/*/bin/kicad-cli.exe"],
        alone: Some(Way {
            script: PYTHON,
            through: &["@/bin/python.exe", "%ProgramFiles%/KiCad/*/bin/python.exe", "%LOCALAPPDATA%/Programs/KiCad/*/bin/python.exe"],
            arguments: &[&["{script}"]],
            surroundings: &[("KICAD_CONFIG_HOME", "{home}"), ("KICAD_DOCUMENTS_HOME", "{home}")],
            ..NOTHING
        }),
        open: None,
        makes: "kicad_pcb, Gerber, drill files, STEP, DXF, SVG, PDF",
        tips: "import pcbnew. Lengths are whole nanometres: mm = pcbnew.FromMM; places are pcbnew.VECTOR2I(mm(10), mm(20)); y counts downwards. \
               b = pcbnew.CreateEmptyBoard(); outline = pcbnew.PCB_SHAPE(b, pcbnew.SHAPE_T_SEGMENT) on pcbnew.Edge_Cuts, closed; tracks pcbnew.PCB_TRACK, \
               vias pcbnew.PCB_VIA; nets pcbnew.NETINFO_ITEM(b, 'GND'), then b.Add(net) and pad.SetNet(net); parts \
               pcbnew.FootprintLoad(folder + '/Resistor_SMD.pretty', 'R_0805_2012Metric'), folder = os.path.join(sys.prefix, '..', 'share', 'kicad', 'footprints'). \
               b.Save('board.kicad_pcb'). Then measure the board: that also runs KiCad's own check. Factory files: subprocess with \
               kicad-cli.exe next to sys.executable: pcb export gerbers -o out/ board.kicad_pcb, pcb export drill -o out/ board.kicad_pcb.",
    },
    // https://blog.autodesk.io/getting-started-with-accoreconsole/ (/i the drawing, /s the
    // script) and https://help.autodesk.com/cloudhelp/2026/ENU/OARX-DevGuide-Managed/files/GUID-C8C65D7A-EC3A-42D8-BF02-4B13C2EA1A4B.htm
    // (COM from outside). /l and /isolate are left out: their values are not documented there.
    Program {
        id: "autocad",
        name: "AutoCAD",
        listed_as: &["AutoCAD 20", "Autodesk AutoCAD"],
        places: &["@/accoreconsole.exe", "%ProgramFiles%/Autodesk/AutoCAD 20*/accoreconsole.exe"],
        alone: Some(Way {
            script: Script::File { ending: "scr", language: "AutoCAD script: one command with its answers per line, AutoLISP in brackets" },
            arguments: &[&["/i", "{file}"], &["/s", "{script}"]],
            needs: Some("the .dwg to work on, or a .dwt template"),
            ..NOTHING
        }),
        open: Some(Way { script: Script::Com(Com { name: "AutoCAD.Application", process: "acad", says: "", first: "", quit: "Quit", leave: "" }), shows: "It works in the open AutoCAD window.", ..NOTHING }),
        makes: "DWG, DXF, PDF",
        tips: "Script: start with FILEDIA 0 and CMDECHO 0, turn object snap off with OSMODE 0, or points jump. Put _. before a command (_.LINE) so that it works in every \
               language. An empty line is Enter, and ends LINE. Coordinates like 10,20. Save a copy: _.SAVEAS 2018 out.dwg, or _.DXFOUT out.dxf 16 to have it measured. \
               Open window: $m = $app.ActiveDocument.ModelSpace; points are [double[]](x,y,z); $m.AddCircle($p, 11.25); $app.ActiveDocument.SendCommand(\"_.ZOOM _E \").",
    },
    // https://help.solidworks.com/2025/English/api/sldworksapi/SOLIDWORKS_Visible_or_BackGround_Example_VB.htm
    // and …/ISketchManager~CreateCircleByRadius.html ("in meters"). ISldWorks::GetProcessID is from
    // the same reference. Nobody has tried it here: SolidWorks is not on this PC.
    Program {
        id: "solidworks",
        name: "SolidWorks",
        listed_as: &["SOLIDWORKS 20"],
        places: &["@/SLDWORKS.exe", "@/SOLIDWORKS/SLDWORKS.exe", "%ProgramFiles%/SOLIDWORKS Corp/SOLIDWORKS*/SLDWORKS.exe"],
        alone: Some(Way { script: Script::Com(Com { name: "SldWorks.Application", process: "SLDWORKS", says: "process $($app.GetProcessID())", first: "$app.Visible = $false", quit: "ExitApp", leave: "" }), ..NOTHING }),
        open: Some(Way { script: Script::Com(Com { name: "SldWorks.Application", process: "SLDWORKS", says: "", first: "", quit: "ExitApp", leave: "" }), shows: "It works in the open SolidWorks window.", ..NOTHING }),
        makes: "SLDPRT, STEP, STL, DXF",
        tips: "All lengths in the API are metres: 6 mm is 0.006. New part: $app.NewDocument(template, 0, 0, 0) with the .prtdot from \
               $app.GetUserPreferenceStringValue(8). Then $m = $app.ActiveDoc. Sketches: $m.SketchManager. Calls return $null or $false when they fail and say nothing: \
               test every result. Rebuild before saving.",
    },
    // https://help.autodesk.com/cloudhelp/ENU/ADSKMCP-FusionDesktopMcp/files/ADSKMCP_FusionDesktopMcp_connecting_to_the_fusion_mcp_server_html.html
    // There is no documented way to run a script without the window, so no `alone`.
    Program {
        id: "fusion",
        name: "Autodesk Fusion",
        listed_as: &["Autodesk Fusion"],
        places: &["%LOCALAPPDATA%/Autodesk/webdeploy/production/*/Fusion360.exe"],
        alone: None,
        open: None,
        makes: "F3D, STEP, STL, DXF",
        tips: "Fusion takes no scripts from outside. It has its own official MCP server for programs like this one: the user turns it on once in Preferences, General, API, \
               \"Fusion MCP Server (runs locally on this device)\". While Fusion is open it answers at http://127.0.0.1:27182/mcp, and its tools can be added to Glider. \
               Lengths in the Fusion API are centimetres. Export an STL and measure it.",
    },
    // https://developer.rhino3d.com/guides/scripting/advanced-cli/ : `rhinocode script file`,
    // "the script server is not started on Rhino launch". Starting Rhino with /runscript is
    // documented too, but it opens the whole window, so it is not used here.
    Program {
        id: "rhino",
        name: "Rhino",
        listed_as: &["Rhino 8", "Rhinoceros 8"],
        places: &["@/System/rhinocode.exe", "%ProgramFiles%/Rhino 8/System/rhinocode.exe"],
        alone: None,
        open: Some(Way { script: PYTHON, arguments: &[&["script"], &["{script}"]], shows: "It works in the open Rhino window.", waits_for: "Rhino", ..NOTHING }),
        makes: "3DM, STEP, STL, DXF, SVG",
        tips: "Rhino 8 must be open, and the user must have typed StartScriptServer in it once. import rhinoscriptsyntax as rs, or Rhino.Geometry for exact solids. \
               Check rs.UnitSystem() (2 is mm) and rs.UnitAbsoluteTolerance() first: booleans fail when the tolerance is too coarse.",
    },
    // https://wiki.inkscape.org/wiki/Using_the_Command_Line (--actions, separated by ";").
    Program {
        id: "inkscape",
        name: "Inkscape",
        listed_as: &["Inkscape"],
        places: &["@/bin/inkscape.exe", "%ProgramFiles%/Inkscape/bin/inkscape.exe"],
        alone: Some(Way { script: Script::Arguments("Inkscape actions, separated by ;"), arguments: &[&["--actions={words}"], &["{file}"]], needs: Some("the .svg to work on"), ..NOTHING }),
        open: None,
        makes: "SVG, PDF, PNG, EPS, DXF",
        tips: "Good for converting and for path operations. To draw something new, write the SVG file yourself with width and height in mm and a matching viewBox. \
               Example: select-all; object-to-path; export-plain-svg; export-filename:out.svg; export-do.",
    },
    // https://docs.gimp.org/3.0/en/gimp-fire-up.html (-i, -d, --batch-interpreter, -b, --quit)
    // and https://developer.gimp.org/resource/script-fu/scriptfu-tools/ (gimp-console, the
    // interpreter plug-in-script-fu-eval, and loading a file). Python batches are left out.
    Program {
        id: "gimp",
        name: "GIMP",
        listed_as: &["GIMP 3"],
        places: &["@/bin/gimp-console-3*.exe", "%ProgramFiles%/GIMP 3/bin/gimp-console-3*.exe", "%LOCALAPPDATA%/Programs/GIMP 3/bin/gimp-console-3*.exe"],
        alone: Some(Way {
            script: Script::File { ending: "scm", language: "Script-Fu (Scheme) for GIMP 3" },
            arguments: &[&["-i"], &["-c"], &["--batch-interpreter=plug-in-script-fu-eval"], &["--batch=(load \"{script}\")"], &["--quit"]],
            ..NOTHING
        }),
        open: None,
        makes: "PNG, JPEG, TIFF, XCF, PSD",
        tips: "Paths inside the script need / instead of \\\\. A path is one text now, not two: (gimp-file-load RUN-NONINTERACTIVE \"C:/a.png\"). Calls return a list: take the first \
               value with car. Flatten before saving a JPEG. Names and arguments changed in GIMP 3, so old examples fail: read the error and adapt. Print with (gimp-message \"…\").",
    },
    // Adobe Photoshop Scripting Guide and Visual Basic Scripting Reference:
    // Application.DoJavaScriptFile, Application.DisplayDialogs (3 = never).
    Program {
        id: "photoshop",
        name: "Adobe Photoshop",
        listed_as: &["Adobe Photoshop 20"],
        places: &["@/Photoshop.exe", "%ProgramFiles%/Adobe/Adobe Photoshop */Photoshop.exe"],
        alone: None,
        open: Some(Way {
            script: Script::ComFile {
                com: Com { name: "Photoshop.Application", process: "Photoshop", says: "", first: "$app.DisplayDialogs = 3", quit: "Quit", leave: "" },
                ending: "jsx",
                language: "ExtendScript (old JavaScript: var, no arrow functions)",
            },
            shows: "It works in the Photoshop window, and opens it if needed.",
            ..NOTHING
        }),
        makes: "PSD, PNG, JPEG, TIFF",
        tips: "Set app.preferences.rulerUnits = Units.PIXELS first. Work on a copy: app.activeDocument.duplicate(). Put everything into activeDocument.suspendHistory('Glider', 'main()') \
               so that one Undo takes it back. The last value of the script is returned as text.",
    },
    // Adobe Illustrator Scripting Reference: Application.DoJavaScriptFile.
    Program {
        id: "illustrator",
        name: "Adobe Illustrator",
        listed_as: &["Adobe Illustrator 20"],
        places: &["@/Support Files/Contents/Windows/Illustrator.exe", "%ProgramFiles%/Adobe/Adobe Illustrator */Support Files/Contents/Windows/Illustrator.exe"],
        alone: None,
        open: Some(Way {
            script: Script::ComFile {
                com: Com { name: "Illustrator.Application", process: "Illustrator", says: "", first: "", quit: "Quit", leave: "" },
                ending: "jsx",
                language: "ExtendScript (old JavaScript: var, no arrow functions)",
            },
            shows: "It works in the Illustrator window, and opens it if needed.",
            ..NOTHING
        }),
        makes: "AI, SVG, PDF, DXF, PNG",
        tips: "Lengths are points: 1 mm = 2.834645669. pathItems.rectangle(top, left, width, height) starts at the top left and y counts upwards. A stroke adds half its width on \
               each side. Set app.userInteractionLevel = UserInteractionLevel.DONTDISPLAYALERTS.",
    },
    // https://learn.microsoft.com/en-us/office/vba/api/excel.application(object) : Hwnd is "the
    // top-level window handle of the Microsoft Excel window". Not tried here: Excel is not on this PC.
    Program {
        id: "excel",
        name: "Microsoft Excel",
        listed_as: &["Microsoft Office", "Microsoft 365", "Microsoft Excel"],
        places: &["@/root/Office16/EXCEL.EXE", "%ProgramFiles%/Microsoft Office/root/Office16/EXCEL.EXE", "%ProgramFiles(x86)%/Microsoft Office/root/Office16/EXCEL.EXE"],
        alone: Some(Way {
            script: Script::Com(Com { name: "Excel.Application", process: "EXCEL", says: "window $($app.Hwnd)", first: "$app.Visible = $false; $app.DisplayAlerts = $false", quit: "Quit", leave: "$app.DisplayAlerts = $true" }),
            ..NOTHING
        }),
        open: Some(Way { script: Script::Com(Com { name: "Excel.Application", process: "EXCEL", says: "", first: "", quit: "Quit", leave: "" }), shows: "It works in the open Excel window.", ..NOTHING }),
        makes: "XLSX, CSV, PDF",
        tips: "$b = $app.Workbooks.Open('C:\\full\\path.xlsx'); relative paths go to Documents. Write formulas in English with $s.Range('C2').Formula = '=A2*B2'. Write many \
               cells at once with .Value2 and a two-dimensional array ([object[,]]::new(rows, columns)). After writing: $app.CalculateFull(), then read the results back and look for \
               #REF! and #NAME?. Save with $b.SaveAs($path, 51) for xlsx, and $b.Close($false).",
    },
    // https://help.libreoffice.org/latest/en-US/text/shared/guide/start_parameters.html
    Program {
        id: "libreoffice",
        name: "LibreOffice",
        listed_as: &["LibreOffice"],
        places: &["@/program/soffice.com", "%ProgramFiles%/LibreOffice/program/soffice.com"],
        alone: Some(Way {
            script: Script::Arguments("LibreOffice command line options"),
            arguments: &[&["-env:UserInstallation={home url}"], &["--headless"], &["--norestore"], &["{words}"]],
            ..NOTHING
        }),
        open: None,
        makes: "PDF, DOCX, XLSX, PPTX, ODT, CSV, HTML",
        tips: "Mostly for converting: --convert-to pdf --outdir . \"C:/a/letter.docx\". Several files can follow. Text from a document: --cat \"C:/a/letter.docx\".",
    },
    // https://ffmpeg.org/ffmpeg.html (-hide_banner, -stdin, -y, -n)
    Program {
        id: "ffmpeg",
        name: "FFmpeg",
        listed_as: &["FFmpeg"],
        places: &["@/ffmpeg*/bin/ffmpeg.exe", "%ProgramFiles%/ffmpeg*/bin/ffmpeg.exe", "C:/ffmpeg*/bin/ffmpeg.exe", "%PATH%/ffmpeg.exe"],
        alone: Some(Way { script: Script::Arguments("FFmpeg options"), arguments: &[&["-hide_banner"], &["-nostdin"], &["{words}"]], ..NOTHING }),
        open: None,
        makes: "MP4, MOV, MKV, GIF, WAV, MP3, PNG",
        tips: "Without -y an existing file is not replaced, and the run fails. -ss before -i is fast, after it exact. For a video that plays everywhere: -c:v libx264 -crf 18 \
               -pix_fmt yuv420p -movflags +faststart, with even width and height. -c copy cuts only at key frames. Put a filter into quotes.",
    },
    // The README that comes with Resolve (Help, Documentation, Developer; copy at
    // https://resolvedevdoc.readthedocs.io/en/latest/readme_resolveapi.html): "DaVinci
    // Resolve needs to be running for a script to be invoked."
    Program {
        id: "resolve",
        name: "DaVinci Resolve",
        listed_as: &["DaVinci Resolve"],
        places: &["%ProgramFiles%/Blackmagic Design/DaVinci Resolve/Resolve.exe"],
        alone: None,
        open: Some(Way {
            script: PYTHON,
            through: &["%LOCALAPPDATA%/Programs/Python/Python3*/python.exe", "%ProgramFiles%/Python3*/python.exe", "%PATH%/python.exe"],
            arguments: &[&["{script}"]],
            surroundings: &[
                ("RESOLVE_SCRIPT_API", "%ProgramData%/Blackmagic Design/DaVinci Resolve/Support/Developer/Scripting"),
                ("RESOLVE_SCRIPT_LIB", "%ProgramFiles%/Blackmagic Design/DaVinci Resolve/fusionscript.dll"),
                ("PYTHONPATH", "%ProgramData%/Blackmagic Design/DaVinci Resolve/Support/Developer/Scripting/Modules"),
            ],
            shows: "It works in the open DaVinci Resolve window.",
            waits_for: "Resolve",
            ..NOTHING
        }),
        makes: "MP4, MOV, timelines (XML, EDL)",
        tips: "Resolve must be open, with Preferences, System, General, External scripting using: Local. import DaVinciResolveScript as dvr; r = dvr.scriptapp('Resolve'); None means it \
               is not open or not allowed. p = r.GetProjectManager().GetCurrentProject(); t = p.GetCurrentTimeline(). Set the frame rate before the first timeline, it cannot be changed \
               later. Calls return False or None when they fail: test them.",
    },
    // https://helpx.adobe.com/after-effects/using/scripts.html : "afterfx -r
    // c:\script_path\example_script.jsx" runs in the open window. -noui is not in Adobe's
    // documentation and was left out.
    Program {
        id: "aftereffects",
        name: "Adobe After Effects",
        listed_as: &["Adobe After Effects 20"],
        places: &["@/Support Files/AfterFX.exe", "%ProgramFiles%/Adobe/Adobe After Effects */Support Files/AfterFX.exe"],
        alone: None,
        open: Some(Way {
            script: Script::File { ending: "jsx", language: "ExtendScript (old JavaScript: var, no arrow functions)" },
            arguments: &[&["-r", "{script}"]],
            shows: "It works in the open After Effects window.",
            waits_for: "AfterFX",
            ..NOTHING
        }),
        makes: "AEP, MOV, PNG frames",
        tips: "Nothing comes back: write results and errors to a file next to the script (needs Preferences, Scripting & Expressions, Allow Scripts To Write Files). Wrap all in \
               app.beginUndoGroup('Glider') and app.endUndoGroup() with try and catch, and never use alert(). Times are seconds, layers and keys count from 1.",
    },
    // https://docs.unity.com/en-us/engine/6000.0/manual/unity-editor/command-line-arguments/editor
    // "you need to place the enclosing script in an Editor folder", "The method you execute
    // must be defined as static", exceptions end with code 1.
    Program {
        id: "unity",
        name: "Unity",
        listed_as: &[],
        places: &["%ProgramFiles%/Unity/Hub/Editor/*/Editor/Unity.exe"],
        alone: Some(Way {
            script: Script::InProject { place: "Assets/Editor/GliderScript.cs", language: "C# with `public static class GliderScript { public static void Run() { … } }`" },
            arguments: &[&["-batchmode"], &["-quit"], &["-projectPath", "{file}"], &["-executeMethod", "GliderScript.Run"], &["-logFile", "-"]],
            needs: Some("the folder of the project, closed in the Unity editor"),
            ..NOTHING
        }),
        open: None,
        makes: "scenes, prefabs, builds",
        tips: "using UnityEditor; using UnityEditor.SceneManagement. Open the scene, change it, EditorSceneManager.MarkSceneDirty and SaveScene, then AssetDatabase.SaveAssets(). Units are \
               metres. Use Debug.Log to report. The project must not be open in the editor. The first start of a project can take many minutes.",
    },
    // https://dev.epicgames.com/documentation/en-us/unreal-engine/scripting-the-unreal-editor-using-python
    Program {
        id: "unreal",
        name: "Unreal Engine",
        listed_as: &[],
        places: &["%ProgramFiles%/Epic Games/UE_*/Engine/Binaries/Win64/UnrealEditor-Cmd.exe"],
        alone: Some(Way {
            script: PYTHON,
            arguments: &[&["{file}"], &["-run=pythonscript"], &["-script={script}"]],
            needs: Some("the .uproject, with the Python Editor Script Plugin turned on"),
            ..NOTHING
        }),
        open: None,
        makes: "assets, levels, FBX",
        tips: "import unreal. No level is loaded: unreal.get_editor_subsystem(unreal.LevelEditorSubsystem).load_level('/Game/Map') first, save_current_level() at the end. Units are \
               centimetres, z is up. Paths of assets start with /Game/. Report with unreal.log.",
    },
];
