Windows Settings
Best way: open the page by name, then use its switch. Never click through the menu.
    use pc {"do":"settings","to":"bluetooth"}
    use pc {"do":"settings","to":"display"}
    use pc {"do":"settings","to":"default apps"}
Volume, mute and media need no window:
    use pc {"do":"volume","to":"30"}
    use pc {"do":"status"}
In the window:
- Switches are toggles with their state in the control list. Set the state you want instead of pressing:
    toggle "Bluetooth" on
- Choices such as scale or resolution are lists: choose. Windows may then ask to keep the change and takes it back after about 15 seconds without an answer.
- Many rows open only after a press on the row itself. Look again after that.
- The search field at the top finds settings by everyday words.
Traps:
- The page loads slowly the first time. Wait until its title is there:
    until text "Bluetooth & devices"
- Greyed out with "Some settings are managed by your organization": this cannot be changed here. Say so.
- A few things still live in the old Control Panel: open "control".
- Turning off a protection, removing an account or resetting the PC always needs the user's own yes.
Check: read the state of the switch again from the list, not from memory.
