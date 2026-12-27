Paint
Open it:
    open "mspaint"
Best way for a simple picture file: write an SVG or let a script draw. Paint itself is for when the user wants to watch.
Turn, cut or convert a picture without Paint:
    use shell {"command":"Add-Type -AssemblyName System.Drawing; $i = [Drawing.Image]::FromFile('C:\\work\\a.png'); $i.Save('C:\\work\\a.jpg', [Drawing.Imaging.ImageFormat]::Jpeg); $i.Dispose()"}
Draw with the real pencil: use draw with an SVG and the place of the white canvas. Look first to get that place.
In the window:
- ctrl+e opens the size of the picture. Set it before drawing. ctrl+w resizes, ctrl+a selects all, ctrl+z takes back, ctrl+s saves, f12 saves under another name.
- Choose tool, then size, then colour, then draw. Colours have names in the control list.
- ctrl+page up and ctrl+page down zoom. At 100% one pixel on the screen is one pixel of the picture if Windows does not scale.
Traps:
- The canvas has no controls inside. Only a picture shows what is on it, so look after drawing.
- Outside the white area nothing is drawn.
- A text can only be changed until you press somewhere else.
- Fill runs out through the smallest gap in a line. Undo at once if the whole picture changes colour.
- JPG makes text and lines dirty. Save as PNG.
Check: look at the canvas, and after saving that the file is there with a new time.
