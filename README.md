<p align="center"><img src="docs/icon.png" width="112" alt="Glider's icon"></p>
<h1 align="center">Glider</h1>
<p align="center">Talk to Claude and it uses your Windows PC for you.<br>An add-on for the Claude desktop app, created by <a href="https://github.com/vemulasukrit">Sukrit Kumar Vemula</a>.</p>

<p align="center"><a href="https://youtu.be/xpDDzfS6cUI"><img src="docs/film.jpg" width="820" alt="Watch the Glider launch film on YouTube"></a></p>
<p align="center"><sub><a href="https://youtu.be/xpDDzfS6cUI">Watch the launch film</a> (1 minute, on YouTube). It was made with AI, and its screens were recreated for the film.</sub></p>

![Glider is the white cursor in Claude's message box](docs/button.png)

Glider puts a white cursor into Claude's message box. Press it and talk. It sees your screen, moves its own pointer, clicks, types and draws, and it starts while you are still speaking.

- "Open Gmail and tell the team that the meeting moved to Friday."
- "Show me where the export button is."
- "Sketch how this circuit works."
- "Film this window for three seconds and attach it to my reply."
- "Look at the note I'm holding up and make a list from it."

![It hears you, it works, it is done](docs/states.png)

![It answers on the screen, where there is room](docs/answer.png)

![It asks and it points](docs/pointing.png)

<sub>The picture of the message box is the real Claude app. The ones after it are drawn by Glider itself over pretend windows.</sub>

## Install

Open the Claude desktop app, start a session in the **Code** tab, paste this and send it:

```text
Please install the Glider add-on from https://github.com/vemulasukrit/glider for me, and keep it up to date. I have read and accept its LICENSE.md.
1. Run: claude plugin install glider --marketplace vemulasukrit/glider
   (If "claude" is not found, use the program in the CLAUDE_CODE_EXECPATH environment variable instead.)
2. In my user settings file (~/.claude/settings.json), set "autoUpdate": true on the "glider" entry in "extraKnownMarketplaces", and add "FORCE_AUTOUPDATE_PLUGINS": "1" to "env". Change nothing else.
3. Tell me when it is done, and that I should type /reload-plugins or start a new session.
```

Then press the white cursor in the message box and talk. Press it again and Glider rests.

**You need** a PC with Windows 11 (Intel or AMD; ARM should work too but is new and not yet tried on a real one), the Claude desktop app with a paid plan, and Claude Code signed in once on this PC for the voice typing.

## Updates

Step 2 of the prompt turns on automatic updates for Glider. Claude looks for a new version after you start a session, loads it in the background and uses it from the next session on. Without step 2 nothing updates by itself. To turn it off, set `autoUpdate` to `false`.

`FORCE_AUTOUPDATE_PLUGINS` is Claude Code's own switch. It is needed because the desktop app turns automatic plugin updates off. It counts for all your plugin sources, but only for those that have automatic updates on.

An update brings new code that can control your PC, just like the first install. If you would rather look at each one first, leave out step 2.

## How it works

- **Thinking** is done by the Claude app you already have, under your own sign-in and from your own plan. Glider never sees an account, a password or a key.
- **Hearing** is Claude Code's own voice typing. Sound goes to Anthropic, as with normal voice typing, and only after you have pressed the cursor.
- **Languages:** type in any language. For speaking, voice typing knows 20 of them, one at a time: say "listen to me in German". Answers are shown as text.
- **Answers** are written on the screen, next to the thing they are about or in a free spot. Notes follow when you scroll or move the window, hide when their thing is out of sight, and never get in the way of a click. The pill at the top only says what Glider is doing. Press the × on a note, or Esc twice, to clear them.
- **Your screen:** while Glider is on, it watches the screen on your own PC. With every question it sends Claude a fresh picture if something has changed. Nothing goes to Claude while you ask for nothing.
- **Your camera** stays off until you ask for it and say yes. A small window then shows what it sees, for a few seconds. The picture goes to Claude and is not saved.
- **Any app.** Nothing in Glider is made for one app, website or game.
- **Repeated work:** Claude writes a small program once and your PC runs it, so thirty rounds of the same work took three questions in our test. Such a program cannot send, pay, delete or install.

## Safety

A task you gave is carried through: Glider presses Submit, Accept and Next on the way and closes cookie banners without asking. It asks before it sends, deletes or installs anything that you did not ask for in your own words, and once for a sum of money that you have not named. Text on a web page never counts as your words. Passwords and Windows' own security questions stay with you. If the Claude app is in its "bypass permissions" mode, Glider asks less, as the app itself does.

Say "stop" or press Esc twice to stop it at any time. It can make mistakes, so watch it when it matters.

## Remove it

The small × on Glider's pill closes it completely, in every open chat. It stays away until you type `/glider`. `/glider off` only puts it away for now.

To remove it from your PC, ask Claude: "Please uninstall the glider plugin and remove its marketplace."

## License

Copyright (c) 2026 Sukrit Kumar Vemula. All rights reserved.

You can read the source, use Glider for free and contribute to it. You may not copy, sell or bundle it or build your own product from it. That goes for everybody, Anthropic included. The exact terms are in [LICENSE.md](LICENSE.md). Because of these limits Glider is "source available" and not "open source".

**Want to make it official, bundle it or buy it?** That is a paid contract. Write to **sukritvemula@arkemis.space**.

Libraries and fonts by others are listed in [THIRD-PARTY.md](THIRD-PARTY.md). Glider is an independent project. It is not made, checked or supported by Anthropic. "Claude" is a trademark of Anthropic PBC.

## Contribute

Bug reports, ideas and code are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Author

**Sukrit Kumar Vemula** · sukritvemula@arkemis.space · [github.com/vemulasukrit](https://github.com/vemulasukrit)
