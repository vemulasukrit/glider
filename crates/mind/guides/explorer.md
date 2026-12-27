File Explorer
Best way: the tool files. It is faster than any window, overwrites nothing and can undo.
    use files {"do":"find","name":"invoice march","type":"pdf"}
    use files {"do":"move","paths":["Downloads/*.pdf"],"to":"Documents/PDFs"}
    use files {"do":"rename","paths":["Pictures/IMG_*.jpg"],"to":"Trip {n}"}
    use files {"do":"recycle","paths":["Downloads/old.zip"]}
    use files {"do":"undo"}
Show the user a folder, or a file in its folder:
    open "Documents\\PDFs"
In the window (only if the user wants to see it done):
- ctrl+l goes to the address field: type a path and press enter. ctrl+f searches, ctrl+shift+n makes a folder, f2 renames, alt+enter shows properties, alt+up goes one folder up.
- Explorer holds only the rows on the screen. Scroll or search before you say that a file is not there.
- Select one row, then shift+click or ctrl+click the others.
Traps:
- Endings may be hidden: "report" can be report.pdf. The tool files shows full names.
- Desktop and Documents may really lie in OneDrive. Use the short names Desktop/ and Documents/, not C:\Users paths.
- A file with only a cloud symbol is not on this PC. Opening it downloads it.
- "In use" means that a program has it open. Close that program first, do not try again and again.
Check: list the target folder and compare number and names.
    use files {"do":"list","paths":["Documents/PDFs"]}
