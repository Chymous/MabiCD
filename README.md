# MabiCD

A light Windows overlay for Mabinogi. It watches skill slots on your screen and shows
their cooldowns wherever you want, with flashes, sounds and early warnings.
Written in Rust, one exe, nothing to install.

![MabiCD in the game: cooldowns in rows under the character, buff reminders on the left](docs/overlay.png)

*In the game: skill cooldowns grouped in rows, buff reminders in a column. Other players blacked out.*

![Skills page: every watched skill with its own style](docs/skills.png)

## What it does and doesn't do

It takes pictures of the small screen areas you pick and draws its own windows.
It does not read game memory, open the game process or send input. The only network use is a check for new versions on GitHub when it starts.

Unofficial and not affiliated with or endorsed by Nexon. Mabinogi and its logo belong to
Nexon. Third-party tools may be against the game's terms of service. Use it at your own risk.

## Features

- **Overlays anywhere**, any size and opacity. Clicks pass through to the game when locked.
- **Live slot or clean icon**, with a radial or bar sweep, countdown text, darkening, grey-out,
  pulse before it ends, flash and border when ready.
- **Layout page**: drag the overlays on a picture of your screen, or straight in the game.
  Select several (drag a box, Ctrl+click or Ctrl+A) to move, resize, change opacity, line up,
  centre or group them at once. Snaps to other overlays, arrow keys move by a pixel.
- **Groups**: rows, columns or grids that re-centre as skills come and go, sorted by time left.
- **Any resolution**: finds your skill slots again after a bar moved or the resolution changed,
  and fits the layout to the new size.
- **Reads the game's own countdown number**, pixel-exact, on any icon however dark or bright.
  That number decides when a skill is on cooldown, so there is nothing to tune.
- **Alerts** when a skill is ready or a few seconds before: sound, your own .wav, or voice.
- **Auto-hide** when another program is in front, or while the inventory or auction house is open.
- **Profiles** for each arcana, with a hotkey to switch, and export/import for sharing.
- **Buffs page**: select the game's buff window once and tick the buffs to track. It reads the time
  each one has left ("1 min 30 sec") straight from the window, warns before it runs out, flashes
  and keeps reminding you while one is missing. The window can sit in a corner.
- Hotkeys, tray icon, start with Windows, light and dark themes.

Everything is optional and set per skill.

## Pictures

| | |
| --- | --- |
| ![Buffs page: ticks the buffs to track in the game's own buff window](docs/buffs.png) | ![Layout page: overlays placed on your screen](docs/layout.png) |
| **Buffs**: pick buffs straight from the game's buff window, with the time each has left. | **Layout**: place, line up and group overlays; select several to change them together. |
| ![Alerts tab: sound, voice, reminders and early warning](docs/alerts.png) | ![Detection tab: the exact slot being watched](docs/detection.png) |
| **Alerts**: sound, voice, reminders while ready, warning before it ends. | **Detection**: the slot it watches, adjustable pixel by pixel, or snapped. |

## Start

1. Run the game in borderless or windowed mode, then start `MabiCD.exe`.
2. Press `Ctrl+Alt+N` and click a skill's slot. The slot under the cursor is outlined for you.
3. Drag the overlay where you want it, scroll on it to resize, right-click for options.
4. Press `Ctrl+Alt+L` to lock.

To add a whole bar, add its first skill, then use **Detection > Add the rest of the bar** and click
the last one. Empty slots and gaps are skipped.

| Hotkey | Action |
| --- | --- |
| `Ctrl+Alt+N` | Add a skill |
| `Ctrl+Alt+L` | Edit layout on/off |
| `Ctrl+Alt+H` | Hide/show overlays |
| `Ctrl+Alt+P` | Combat mode on/off (off pauses everything) |
| `Ctrl+Alt+J` | Next profile |
| `Ctrl+Alt+B` | Recapture all baselines (all skills must be ready) |
| `Ctrl+Alt+S` | Settings |

All can be changed. Settings are stored in `%APPDATA%\MabiCD`.

## If something is off

The settings window has a Help page. In short:

- Open the skill's **Detection** tab while it cools down. It should say the number it reads.
  If not, click **Snap to the slot**, or adjust the frame pixel by pixel.
- Moved a bar: **Find moved slots** under the skill list.
- Changed resolution: the **Layout** page offers to fit everything.
- All black: the game is in exclusive fullscreen. Use borderless.

## How it works

Mabinogi draws every digit with exactly the same pixels, black outline included, so the countdown is
found by looking those pixels up (`assets/digit_pixels.json`): no text recognition library, and it
works on any icon. A scaled interface is handled by scaling the digits. Things without a number, like
buffs, are compared with a picture of the slot instead. Slots are found by their black edges. All slots are copied from the screen in as few grabs as possible.

The overlay and the settings window are separate processes of the same exe, so the overlay
stays small (about 20 MB) while you play.

| File | Contents |
| --- | --- |
| `src/engine.rs` | Main loop, tray, hotkeys, picking areas |
| `src/digits.rs`, `src/detect.rs`, `src/timer.rs` | Reading numbers, picture comparison, countdown |
| `src/slots.rs` | Finding slots by their edges, and by their pictures |
| `src/item.rs`, `src/render.rs`, `src/layout.rs` | One overlay, its drawing, groups |
| `src/grabber.rs`, `src/surface.rs` | Screen copies |
| `src/update.rs` | Checking GitHub for a new version at start |
| `src/ui/` | Settings window (egui, theme from Flashless) |

## Download

Get the latest `MabiCD-<version>.zip` from [Releases](https://github.com/Chymous/MabiCD/releases/latest), unzip it anywhere and run `MabiCD.exe`. Nothing to install. Windows may warn that the app is unrecognised: **More info > Run anyway**.

When MabiCD starts it checks Releases for a newer version and asks whether you want to download it. That check is the only time it goes online.

Command line: `--minimized`, `--data <folder>`, `--log <file>`.

## License

MIT for the code. The Mabinogi logo in the icon is Nexon's and not covered by it.
