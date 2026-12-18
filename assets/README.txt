MabiCD 1.0.0
Cooldown and buff overlay for Mabinogi

MabiCD watches your skill slots and buff window and shows countdowns, flashes and
voice alerts wherever you put them. It only looks at the screen: it doesn't read game
memory, touch the game files or press keys for you. It only goes online to check GitHub
for a new version when it starts.

Unofficial, not made by or connected to Nexon. Third-party tools may be against the
game's terms of service. Use it at your own risk.


GETTING STARTED

1. Run Mabinogi in borderless or windowed mode (not exclusive fullscreen).
2. Unzip this folder anywhere and double-click MabiCD.exe. Nothing to install.
   Windows may warn that the app is unrecognised: More info > Run anyway.
3. A settings window opens and an icon appears in the tray (bottom right).

Skills (cooldowns)
- With the skill ready, press Ctrl+Alt+N in game and click the skill's slot.
- Drag the new overlay where you want it and scroll on it to resize.
- Press Ctrl+Alt+L to lock it, so clicks go through to the game.
- Whole bar: add the first skill, then Detection > "Add the rest of the bar".

Buffs
- Open the game's buff window and make it tall enough to show your buffs.
- In MabiCD go to Buffs > "Select the buff window" and drag a box over it.
- Tick the buffs you want. By default each one flashes red while it is missing.
- Edit a buff for more: a warning X seconds before it runs out, a spoken reminder,
  or another icon (for example the skill from your bar).
- The buff window has to stay open, but it can sit in a corner.

Layout page
- Drag across empty space or Ctrl+click to select several overlays, then drag one
  to move them all. Arrow keys move the selection 1 pixel (Shift: 10).
- With several selected: one size for all, line them up with a set spacing, centre
  them, or make a row or column group of them.
- "Snap to other overlays" lines up edges while you drag.
- No slot found when adding a skill? Scroll to size the box. Its usual size is in
  Settings > Overlay > Slot size (automatic: the size of your skills so far).


HOTKEYS (all can be changed)

Ctrl+Alt+N   add a skill
Ctrl+Alt+L   move overlays / lock them
Ctrl+Alt+H   hide or show overlays
Ctrl+Alt+P   pause
Ctrl+Alt+J   next profile
Ctrl+Alt+S   settings


IF SOMETHING IS OFF

- Overlays all black: the game is in exclusive fullscreen. Use borderless.
- Moved a skill bar: "Find moved slots" under the skill list.
- Moved the buff window: Buffs > "Select it again".
- Changed resolution: the Layout page offers to fit everything.
- The Help page in the settings window has more.

Settings are kept in %APPDATA%\MabiCD. To remove MabiCD, quit it from the tray icon,
turn off "Start with Windows" if you turned it on, and delete this folder and that one.

Free and open source, MIT licence (LICENSE.txt).
