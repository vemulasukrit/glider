PowerPoint
Best way: a script through PowerPoint itself, in one shell command.
Make a PDF of a presentation (32 = PDF):
    use shell {"command":"$p = New-Object -ComObject PowerPoint.Application; $d = $p.Presentations.Open('C:\\work\\talk.pptx', -1, 0, 0); $d.SaveAs('C:\\work\\talk.pdf', 32); $d.Close(); if ($p.Presentations.Count -eq 0) { $p.Quit() }"}
Work in the presentation that the user has open:
    use shell {"command":"$p = [Runtime.InteropServices.Marshal]::GetActiveObject('PowerPoint.Application'); $p.ActivePresentation.Slides.Count"}
- New slide at the end: $l = $d.SlideMaster.CustomLayouts.Item(2); $s = $d.Slides.AddSlide($d.Slides.Count + 1, $l). Layout 2 is title and content in the standard design.
- Fill the places of the layout: $s.Shapes.Item(1).TextFrame.TextRange.Text = 'Title'. Lines in a list are separated by `r.
- Picture: $s.Shapes.AddPicture($full, 0, -1, $left, $top). Sizes are points: 72 are one inch, a wide slide is 960 x 540.
- One thought on each slide, few words, text of 18 points or more.
Traps:
- There is only one PowerPoint for everybody. Quit would also close what the user has open, so only call it when no presentation is left.
- Text that does not fit runs out of its box without a message. Compare TextFrame.TextRange.BoundHeight with the height of the shape.
- Yes and no are -1 and 0 here.
In the window: f5 starts the show, escape ends it, ctrl+m makes a new slide.
Check: export a slide and look at it: $s.Export('C:\work\slide1.png', 'PNG', 1280, 720).
