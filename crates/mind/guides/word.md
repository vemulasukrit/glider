Word
Best way: a script through Word itself, in one shell command.
Make a PDF of a document (17 = PDF):
    use shell {"command":"$w = New-Object -ComObject Word.Application; try { $d = $w.Documents.Open('C:\\work\\letter.docx', $false, $true); $d.SaveAs2('C:\\work\\letter.pdf', 17); $d.Close(0) } finally { $w.Quit(0) }"}
Work in the document that the user has open:
    use shell {"command":"$w = [Runtime.InteropServices.Marshal]::GetActiveObject('Word.Application'); $w.ActiveDocument.FullName; $w.ActiveDocument.Paragraphs.Count"}
Read a document without Word:
    use files {"do":"read","paths":["Documents/letter.docx"]}
- Use styles instead of fonts and sizes: $p.Style = -2 is Heading 1 in every language, -3 is Heading 2, -1 is Normal.
- Text goes to the end with $d.Content.InsertAfter("text`r").
- For a long text write everything in one go, then format.
In the window: ctrl+s saves, f12 saves under another name, ctrl+h replaces, ctrl+end goes to the end. The text is set where the cursor is, so press into the text first.
Traps:
- A Word that you started without a window stays in memory if you do not call Quit. Always use try and finally as above.
- Never call Quit on the Word that the user has open.
- Relative paths point to another folder than you think. Use full paths.
- Protected View means read only until the user allows editing.
- With tracked changes on ($d.TrackRevisions) every edit shows as a change. Ask before you accept or reject any.
Check: the file exists and has pages: $d.ComputeStatistics(2) counts them. Read the changed paragraph back.
