# MabiCD

Cooldown and buff overlay for Mabinogi, for Windows. You pick skill slots on your screen and
MabiCD shows their cooldowns where you want them. It can also flash, play a sound or say the
skill's name when one is ready.


UI is ai generated slop will fix sometime idk when

![MabiCD in the game](docs/overlay.png)

My own setup. Other players are blacked out.

![Skills page](docs/skills.png)

It only takes screenshots of the slots you picked. It doesn't read game memory, open the game
process or send input. It goes online once at start, to check GitHub for a new version.

Not made by or affiliated with Nexon. Mabinogi and its logo belong to Nexon. Third-party tools
may be against the game's terms of service, so use it at your own risk.

## Features

- Overlays can go anywhere on screen, at any size and opacity. Once locked, clicks go through
  to the game.
- An overlay can show a copy of the slot or the plain icon, with a radial or bar sweep and the
  time left. It can also darken, grey out, pulse before the end, or flash when ready.
- On the Layout page you drag overlays around on a picture of your screen. Drag a box,
  Ctrl+click or press Ctrl+A to select several, then move, resize, line up, centre or group
  them, or change their opacity, all at once. Overlays snap to each other's edges, and the
  arrow keys or the arrow buttons move them by a pixel. A faint grid helps you line things
  up; you set how far apart its lines are.
- Groups are rows, columns or grids. They re-centre as skills come and go and can be sorted by
  time left.
- If a bar moves or you change resolution, it finds your slots again and fits the layout to
  the new size.
- It reads the cooldown number the game draws on the slot. That number decides when a skill is
  on cooldown, so there are no thresholds to tune.
- Alerts when a skill is ready, or a few seconds before. Use the built-in sound, your own .wav
  or a voice.
- Overlays hide when another program is in front, or while the inventory or auction house is
  open.
- One profile per arcana, a hotkey to switch between them, and export/import to share them.
- Buffs: select the game's buff window once and tick the buffs you care about. MabiCD reads
  the time left on each one ("1 min 30 sec"), warns before it runs out and flashes while it's
  missing. The buff window has to stay open but can sit in a corner.
- Boss debuffs: pick the debuffs you care about, and the ones missing on the boss are listed
  right above its health bar. In its last 10 seconds a debuff is listed with the seconds left.
  It can also say "Buff missing" when one drops off. This reads the health bar at the bottom of
  the screen, so it does nothing on bosses that don't show debuffs there, like Zebach.
- Hotkeys, a tray icon, start with Windows, and light and dark themes.

![Missing debuffs above a boss's health bar](docs/boss.png)

The panel with the missing debuffs, drawn on a frame of a recorded fight.

All of it is optional and set per skill.

| | |
| --- | --- |
| ![Buffs page](docs/buffs.png) | ![Layout page](docs/layout.png) |
| Buffs | Layout |
| ![Alerts tab](docs/alerts.png) | ![Detection tab](docs/detection.png) |
| Alerts | Detection |

## Start

1. Run the game in borderless or windowed mode, then start `MabiCD.exe`.
2. Press `Ctrl+Alt+N` and click a skill's slot. The slot under the cursor gets an outline.
3. Drag the overlay where you want it. Scroll on it to resize, right-click for options.
4. Press `Ctrl+Alt+L` to lock.

To add a whole bar, add its first skill, go to **Detection > Add the rest of the bar** and click
the last one. Empty slots are skipped.

| Hotkey | Action |
| --- | --- |
| `Ctrl+Alt+N` | Add a skill |
| `Ctrl+Alt+L` | Edit layout on/off |
| `Ctrl+Alt+H` | Hide/show overlays |
| `Ctrl+Alt+P` | Combat mode on/off (off pauses everything) |
| `Ctrl+Alt+J` | Next profile |
| `Ctrl+Alt+B` | Recapture all baselines (all skills must be ready) |
| `Ctrl+Alt+S` | Settings |

You can change all of them. Settings are saved in `%APPDATA%\MabiCD`.

## Problems

There's a Help page in the settings window. The common ones:

- A skill doesn't count down: open its **Detection** tab while it's on cooldown. It should show
  the number it reads. If it doesn't, click **Snap to the slot** or move the frame by hand.
- You moved a bar: click **Find moved slots** under the skill list.
- You changed resolution: the **Layout** page offers to fit everything.
- A debuff on the boss is called missing: open its **Detection** tab during the fight. It shows
  what MabiCD sees. This was made and tested with the interface at its normal size; with a
  scaled interface it may miss some.
- Overlays are all black: the game is in exclusive fullscreen. Switch to borderless.
- Overlays are gone: they may be hidden. Click **Toggle overlay** at the bottom of the settings
  window, or press `Ctrl+Alt+H`.

## How it works

Mabinogi draws each digit with the same pixels every time, black outline included. MabiCD
finds the countdown by matching those pixels (`assets/digit_pixels.json`) instead of using text
recognition, so the icon behind the number doesn't matter. If the interface is scaled, the
digits are scaled to match. Buffs and other slots without a number are compared against a
picture of the slot. Slots are found by their black edges, and nearby slots are grabbed from the
screen together.

For boss debuffs it first finds the health bar by its outline, then looks for each icon anywhere
in the row above it, since their order keeps changing. Icons fade in and out in their last 10
seconds, so faded ones are matched too, and the seconds under them are read like the others.

The overlay and the settings window are two processes of the same exe, so while you play only
the overlay runs (about 20 MB).

| File | Contents |
| --- | --- |
| `src/engine.rs` | Main loop, tray, hotkeys, picking areas |
| `src/digits.rs`, `src/detect.rs`, `src/timer.rs` | Reading numbers, picture comparison, countdown |
| `src/slots.rs` | Finding slots by their edges and by their pictures |
| `src/boss.rs`, `src/panel.rs` | Boss debuffs: finding the bar and its icons, the panel above it |
| `src/item.rs`, `src/render.rs`, `src/layout.rs` | One overlay, its drawing, groups |
| `src/grabber.rs`, `src/surface.rs` | Screen copies |
| `src/update.rs` | Version check at start |
| `src/ui/` | Settings window (egui, theme from Flashless) |

## Download

Get `MabiCD-<version>.zip` from [Releases](https://github.com/Chymous/MabiCD/releases/latest),
unzip it anywhere and run `MabiCD.exe`. If Windows says the app is unrecognised, click
**More info > Run anyway**. When a new version is out, MabiCD asks at start whether you want it.

Command line: `--minimized`, `--data <folder>`, `--log <file>`.

## License

MIT for the code. The Mabinogi logo in the icon belongs to Nexon and isn't covered by it.
