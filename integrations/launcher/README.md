# VERA20K Launcher

Native desktop multiplayer launcher for **VERA20k** (*Command & Conquer: Red Alert 2 — Yuri's Revenge*), built with **Tauri v2 (Rust)** + **Vite / TypeScript / Tailwind CSS** + a real-time **8K WebGL2 spinning Planet Earth** backdrop.

> **Architecture & Boundary:** This launcher lives under `integrations/launcher/` as a standalone Tauri v2 desktop application with its own Cargo workspace (`integrations/launcher/src-tauri`). It communicates with the `vera20k` game binary strictly over process CLI contracts (`--version`, `--probe`, `--generate-map`, `-SPAWN` with `spawn.ini`) and VERA20k Online Lobby Protocol v4. No retail game assets are included. See [../../LEGAL.md](../../LEGAL.md) for license and VERA20K branding terms and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party media and library notices.

## Features

- **Native Windows, macOS & Linux desktop shell** (Tauri v2 using native WebView2 on Windows, WKWebView on macOS, and WebKitGTK on Linux)
- **Live 8K WebGL2 Spinning Planet Earth** non-interactive orbital backdrop with Solar System Scope / NASA Blue Marble daylight imagery, 4K drifting clouds, 8× anisotropic mipmapping, atmospheric orbital effects, and **Orbit View**
- **13 UI languages** matching the VERA20k engine (English, 简体中文, 繁體中文, Deutsch, Español, Português (Brasil), Русский, 한국어, العربية, ไทย, Tiếng Việt, Türkçe, Svenska) with first-run OS locale auto-detection, instant top-bar switching, and script-aware typography
- **Orbital Glass workspace:** Open Lobbies, Room Studio (OS team balancing, clickable spawn pins), Quick Match, Watch Live, Leaderboard, Collection & Achievement Badges, Map Library, Mods & live `--probe` Inspector, Replays, Campaign, and Offline Skirmish
- **Live VERA20k Online Protocol v4 integration:** HTTPS + WebSocket lobby client, auth/guest sessions, UDP relay ping probes, live Watch streams, and SHA-256 verified online map downloads
- **Real VERA20k CLI & Updater integration (Rust backend):**
  - Auto-detection & native file pickers for `vera20k(.exe)` and retail `ra2_dir`
  - Live `vera20k --version`, `--probe`, `--generate-map` (`VR1-…` share codes), and `-SPAWN` (`spawn.ini`) launch handoff
  - Ed25519-verified engine & desktop launcher update checks and one-click in-place installs via `downloads.vera20k.org` (with SHA-256 verified GitHub Releases fallback)

## Playing with mods

Open **Collection → Mods** and choose **Add folder** or **Add ZIP**. Select
the folder containing the mod files or the downloaded archive. The launcher
installs it in the game profile, checks it with the engine and keeps the
previous selection if the check fails. You can also select an installed mod
beside the heading in Skirmish, Campaign and custom rooms.

The launcher starts with the game's saved selection if you have no launcher
preference. Choose **Stock Yuri's Revenge (No Mod)** to remember an unmodded
setup. Quick Match requires stock rules. Players in custom rooms must have
matching game data.

## Discord activity

The launcher uses the VERA20K Discord application by default. Turn off
Rich Presence under **Settings → Launcher** to hide launcher activity.
When a game starts, it controls its own activity through the in-game
setting. Saved opt-outs remain off.

## Returning to a match

If the game crashes or the computer loses power during a match started
from the launcher, reopen it on the same computer and choose **Reconnect
to Match** in VERA Online before signing in again. Guests can reconnect
too. The other players keep playing. The server holds your seat for ten
minutes after losing contact. Wait for the game to catch up before giving
orders. Quitting or closing the game normally ends your participation.

A room with Computer Takeover also lets you return after you quit. The
computer plays your base meanwhile. You can close the launcher and still
return. The offer ends after ten minutes, when the match is over, or when
you join another room or Quick Match, sign out or sign in again.

## Game Options

The settings gear opens Game Options once an installation is selected. The
launcher asks the selected game for the available controls and saves edits to
that game's profile. Quick settings and the individual pages share one draft.
Apply saves the draft. Discard restores the last saved values. Launcher music,
UI scale and the five launch overrides remain independent.

The logo returns to Home. On the first visit, Home helps players find the
game and their original files. Game setup lists missing archives. Quick
actions (Ctrl+K or ⌘K) opens a searchable list of destinations and commands.
The launcher remembers the last page opened.
Hosts return to the lobby list after restarting, never to a stale room.

Launcher settings group appearance, menu music, alerts, updates and Discord
separately. Game setup expands paths when files are missing. Search in Game
Options includes the categories under More settings.

Both map pickers filter by player count. Hover over a row or focus it with
the keyboard to preview a map, then select it. A room password is optional.
It follows the game's own limit of 8 characters without spaces, commas or
semicolons, so players can also join from the game. Turning off Require
password clears the entry before creating the room.

* **Campaign** remembers the mission selection, speed, difficulty and cheats.
* **Skirmish** keeps its own speed, rules, map, roster and cheats. Easy, Medium
  and Brutal use the original AI. VERA AI selects the adaptive commander.
  Presets apply match rules across maps, keeping the players, AI type and cheats.
  Saving with an existing name offers Replace. Restore defaults also clears cheats.
* **Multiplayer** remembers locally edited custom room rules. Joining a room
  respects the host and reopening keeps room settings. Quick Match remembers
  preferred country and color independently of the host's fixed rules.
  The Ready count includes players and spectators. The roster shows who
  needs a map, is downloading one or is still syncing. Clients that do
  not report transfers may show Needs map or Syncing until verification.
  The host can start once everyone is ready. If the host's map does not
  reach the lobby, the room shows a Retry button.
  The lobby supplies the base Rules, Art, AI and game mode INIs. If the
  lobby still finds a gameplay difference, hover over **Game data differs**
  in the roster. Version conflicts appear in room chat with details.
  Use Retry sync if your local game check failed.

The launcher imports unset offline preferences from the game once. Changes to
the game's own menu defaults do not replace saved setups. Engines supporting
`OfflineCheats` also allow distinct cheat settings for the two offline modes.
The settings search covers game controls and links to the play modes. Shared
offline rules, graphics, audio and key bindings stay in the game profile.
Rematches reuse the launched speed, difficulty and offline cheat setting.

The desktop command `vera20k --probe --options` prints a read-only JSON snapshot.
The launcher passes the same game path, mod and caption language as its normal
probe. Adding `--stdin` reads one versioned JSON request, bounded at 256 KiB.
Version 1 accepts monitor dimensions and scale factors, optional `keyboard`
discovery and optional edits. The normal probe carries no preference data.
Older games reject the new switch without starting a game window.

For startup and game exit, `{"version":1,"defaultsOnly":true}` reads just
`matchDefaults`. Its `gameSpeed` is the stored launch code and `difficulty`
is the campaign level (0–2). The optional `offlineCheats` field indicates the
engine accepts the offline launch override.
Full snapshots include these values too.
The launcher can also read the original version 1 sliders. Games without
the options command retain the previous launcher setup.

Edits need the revision returned by the snapshot. For example, a request to
set music to 60% and battle zoom to 150% looks like this.

```json
{"version":1,"revision":"<current revision>","changes":{"Score":60,"Zoom":"150"}}
```

A co-pilot picker appears only when there are installed choices. If the saved
file is missing, the engine returns an empty value and `missingSelection`
set to true. Show a placeholder until the player picks a file or chooses Off.
An explicit Off sends the empty string and clears the old selection. Use the
rows returned by Apply, since revoking the last automation permission can
remove its switch.

Use the types and choices returned for each row. The engine validates the
complete draft before writing. A changed or busy profile requires a reload or
retry. Keyboard edits use an ordered list of `{command,key}` assignments and
can restore archive defaults with `resetKeys`. After a successful write,
`rulesChanged` triggers a fresh compatibility probe before another skirmish.

## Development

### Prerequisites
- Node.js 20+
- Rust 1.80+ (`rustup`)
- On Windows: Visual Studio Build Tools (C++ workload) & WebView2 (preinstalled on Windows 10/11)
- On Linux: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `libxdo-dev`, `libssl-dev`, `file`

### Run locally

```bash
cd integrations/launcher
npm install
npm run tauri dev
```

### Run tests

```bash
cd integrations/launcher
npm run test:all
```

### Build native installer

```bash
cd integrations/launcher
npm run tauri build
```

- **Windows:** produces `.msi` and NSIS `.exe` installers under `integrations/launcher/src-tauri/target/release/bundle/`
- **macOS:** produces `.app` and `.dmg` under `integrations/launcher/src-tauri/target/release/bundle/`
- **Linux:** produces `.AppImage`, `.deb`, and `.rpm` under `integrations/launcher/src-tauri/target/release/bundle/`

### Releases

The launcher ships with the game: every dev build and release of VERA20k
(`.github/workflows/release.yml`) also builds its NSIS setup, one universal
macOS `.dmg` (signed and notarized like the game's) and an x64 `.deb` for
Debian and Ubuntu, from the same commit and with the game's version
(`.github/workflows/launcher-installers.yml`). The `.deb` requires WebKitGTK
2.40 or later (`bundle.linux.deb.depends` in `tauri.conf.json`), which wry's
`linux-body` feature needs; raise it when wry needs more. The version lives
only in `src-tauri/Cargo.toml` (and its `Cargo.lock` entry); the release
refuses to start when it differs from the game's. To try a branch's
installers, unsigned, run Desktop Launcher (`launcher.yml`) by hand with
`bundle` set.

### Optional launcher counts

Settings → Launcher → Updates contains an opt-in switch, off by default for
both new and existing configurations. It takes effect after saving. Turning
it off also stops new sends in the current process if the save fails. An
already submitted request can still finish.

With consent, the native launcher sends a fixed event label to VERA20k for
opens, update check and installer outcomes, and exits of managed online games.
Replays, watching and offline games are excluded. It sends no account, game
or device identifier, log, path, version or error string. The service sees
the connection address for ordinary delivery and rate limiting. The event
body is empty. Reports have a three-second timeout, no redirects, no retry
and no local queue. A custom lobby never receives these events.

The operator sees voluntary event totals. A restart or installer handoff
does not confirm installation. A fallback handoff can follow a failed
automatic update. Shutdown may interrupt the last delivery, especially
during self-update. Failed online exits include controlled
errors. Known fatal process signals and Windows exceptions count separately.
These events cannot establish a crash rate for all players. Collection
requires the lobby's separate launcher reporting switch.

Separately, online sign-in includes the OS family alongside the game version
so operators can compare connection and launch outcomes across platforms.
