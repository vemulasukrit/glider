KiCad
Best way: Python with pcbnew for boards, kicad-cli for checks and factory files. No window.
    use expert {"program":"KiCad","script":"import pcbnew\nmm = pcbnew.FromMM\nb = pcbnew.LoadBoard(r'C:\\work\\board.kicad_pcb')\nprint(len(b.GetFootprints()), len(b.GetTracks()))"}
Then always measure. This also runs KiCad's own check:
    use measure {"file":"C:\\work\\board.kicad_pcb","want":[{"size":[50,30]}]}
- Lengths are whole nanometres: use mm(0.25). Places are pcbnew.VECTOR2I(mm(10), mm(20)), and y counts downwards.
- The outline is one closed line on pcbnew.Edge_Cuts.
- Every pad needs its net before tracks mean anything. Track, via and pad of one net have the same net number.
- Usual sizes: signal 0.25 mm, power 0.5 mm or more, space 0.2 mm, via 0.8 with a hole of 0.4.
- A copper area has to be filled before the check: pcbnew.ZONE_FILLER(b).Fill(b.Zones()).
- Factory files with kicad-cli.exe beside sys.executable: pcb export gerbers -o out/ board.kicad_pcb and pcb export drill -o out/ board.kicad_pcb.
Traps:
- A board that is open in the window does not see changes from outside, and saving there overwrites them. Ask the user to close it first.
- Work on a copy, and keep the .kicad_pro file with the same name beside it: the rules of the board stand there.
- Names of parts must fit the library exactly, like R_0805_2012Metric.
- Schematics have no Python here. Change them in the window, or as text with great care.
Check: no unconnected pads and no errors in the check. Warnings are told to the user.
