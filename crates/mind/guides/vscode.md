VS Code
Best way: change files directly. VS Code shows the new text by itself if the file has no unsaved changes.
    use files {"do":"read","paths":["C:\\work\\app\\main.py"],"lines":"1-200"}
    use files {"do":"edit","paths":["C:\\work\\app\\main.py"],"old":"timeout = 5","new":"timeout = 30"}
Open a folder, or a file at a line:
    use shell {"command":"code 'C:\\work\\app'"}
    use shell {"command":"code -g 'C:\\work\\app\\main.py:42'"}
Run tests and programs through shell, not through the terminal in the window: then you can read what comes out.
    use shell {"command":"python -m pytest -q","folder":"C:\\work\\app","seconds":300}
In the window:
- ctrl+shift+p opens all commands: type the name and press enter. ctrl+p opens a file by name, ctrl+g goes to a line, ctrl+shift+f searches everywhere, ctrl+s saves, ctrl+` shows the terminal.
Traps:
- The control list holds little of the text in the editor. Read the file instead.
- A dot instead of the cross on a tab means unsaved changes. Changing that file from outside makes a conflict. Save first.
- Typing in the editor adds brackets and quotes by itself. Larger pieces go through the tool files.
- "code" may be missing in PATH. Then open "visual studio code" and use ctrl+o.
- Restricted Mode asks whether the folder is trusted. That is for the user to say.
Check: run the test or the program and read the last lines.
