---
layout: default
title: "Play Profiles in older versions"
lang: en
---

# Play Profiles in older versions

You can now open all available settings directly in **Options** and
**Skirmish → Game Options**. See the [menu reference](menu-reference.md)
for the current controls.

VERA20k keeps the settings already saved in `VERA.INI` and your saved
Skirmish setups. It leaves files in `PlayProfiles/` alone and ignores
`ActiveProfile` and mod presets during play.

## Longer production queues

In offline **Skirmish**, select **Game Options → Longer Queues**.
Choose 50, 100, 250, 500 or 1,000 orders per queue, including the active build.
For example, 50 lets you train one unit and line up 49 more. Turn on
**Building Production Queue** separately to queue structures. With
[per-factory queues](multi-factory-production.md), each factory contributes
its own capacity.

**Off** (the default) keeps the game’s limit. A mod that disables queuing or
already allows more keeps its setting. Map and mode overrides still apply.
VERA20k saves the selected total as `ProductionQueueLimit` under `[VERA]`
in `VERA.INI`, with 0 for Off. This choice leaves campaign and multiplayer
rules and the Shift-click batch size unchanged.

## Using an older version with Play Profiles

The instructions below apply to versions that have a **Profile** dropdown.

Choose a **Profile** from the dropdown in **Options** or **Skirmish**.
The name on the dropdown shows which profile is active. Point at a choice to
see what it includes. The menus update as soon as you select it.

| Choose | What you see |
| --- | --- |
| **Basic** (default) | Everyday display, language, sound and gameplay settings. Skirmish opens with a compact setup screen. |
| **Advanced** | All available controls, including hardware settings, General, Enhancements, Experimental, Extensions, Skirmish team tools, saved setups, Game Options and extra in-game tabs. |

Switching between the two built-in menus keeps your settings and match rules.
Opening Advanced does not enable cheats, automation or experimental features.
In Basic, **Game Options** still appears when a match rule or superweapon limit
differs from its expected value, so you can inspect or undo the change.

## Editing a profile

Open **Options → Profiles** or **Customize Profiles…** in Skirmish. The
editor opens on your active profile. The **Editing** dropdown lets you look
at another profile without switching to it. Choose **Use Profile** when
you want to apply it.

Search for a setting or scroll through the list. Click the part you want
to change.

| Column | What it does |
| --- | --- |
| **Setting** | Select the row to read what the setting does. |
| **In menus** | Click **Shown** or **Hidden** to change whether the control appears. A group count like **3/5** means three controls are visible. Click the count to show or hide the group. |
| **Value** | Click to switch a setting on or off, or advance through its choices. Right-click a value to step back. An asterisk marks a value saved in this profile. |

For example, find **Fog of War** and click **Shown** to hide the control
while keeping its current value. Click **On** or **Off** to change the rule
itself. Blank cells mean the profile has no separate control in that column.
Some settings only affect your own display or controls. Match rules apply to
Skirmish and can also supply defaults when hosting a room.

Edits save immediately. Editing Basic, Advanced or a mod preset creates a
personal copy on the first change. If the preset was active, its copy becomes
active. Editing an inactive copy leaves the current game alone.

**Copy Profile** on active Basic or Advanced records your current non-default
portable settings and menu choices. You can rename, share, import or delete
custom profiles. VERA20k keeps previous personal values locally in
`_baseline.json` and restores them when you switch to a profile without
those overrides. The profile selector, language and keyboard settings remain
accessible. Android also keeps touch controls available.

### Keyboard shortcuts

- **Ctrl+F** or **Cmd+F** focuses search. **Tab** switches between the input
  and the list. **Esc** clears a search or cancels an open dropdown.
- **F4** opens the profile picker. Use the arrow keys and **Enter** to choose.
- **Up**, **Down**, **Page Up**, **Page Down**, **Home** and **End** move
  through the settings list.
- **Space** toggles visibility where available. **Enter** and **Right Arrow**
  advance a value. **Left Arrow** steps back.
- **Delete** or **Backspace** on a selected row clears its saved value.
  An active profile restores your previous value. If there is no override,
  a modified active value returns to its standard setting.

## Portable vs. global settings

**Right-Click Orders**, **Mouse Wheel Zoom**, **Mouse Wheel Unit Queue**,
**Shift-Click Batch Queue** and **Widescreen Menus** each have one setting
across profiles. Change them in **Options**. In the profile editor, use
**In menus** to show or hide each control. Its **Value** cell stays empty.
Hiding a control leaves its behavior unchanged.

The **Zoom** level is also global and stays available on the main Options
screen. Mouse Wheel Zoom determines whether you can zoom with the wheel.
If a profile shows individual mouse controls and hides the Enhancements
page, those controls appear under **UI Options** on the main screen.

Older profiles and share codes keep their menu choices. The game ignores
any saved values for these five preferences and keeps your current settings.
Color Vision, Team Color Strength, Original 4:3 Shape and Smooth Online Menus
can still have different values in each profile.

Other global settings stay in `VERA.INI` and `Account.json`. They include

- Game, settings, and install folders (`GameDir`, `SettingsDir`, `InstallDir`,
  `InstallId`).
- Online account and identity (`Account.json`, `OnlineName`, `OnlineLocale`).
- Active mod and INI overrides (`Mod`, `[INI]` roots).
- Hardware, audio, and display setup (`Display`, `GraphicsAPI`, `FullScreen`, `VSync`,
  `HighRefreshRateInBattle`, `AudioOutput`, and volume sliders).
- Interface language, keyboard bindings (`[Hotkey]`), `InputDelayTicks`, and
  `SkipUpdate`.

## Mod-shipped Play Profiles

A mod can include a recommended Play Profile at `Mods/<YourMod>/veraprofile.json`
using the same JSON v1 format (export or copy any `<slug>.veraprofile.json` from
`PlayProfiles/` and rename it to `veraprofile.json`).

- **Automatic activation on first launch:** the first time you launch a mod that ships
  `veraprofile.json`, VERA20k automatically activates its preset (`mod-default`) and
  places it at the top of both **Profile** dropdowns and **Options → Profiles**.
- **Per-mod memory & clean return to vanilla:** VERA20k remembers your chosen Play
  Profile separately for vanilla and for each mod. Switching back to **No mod** (or to
  another mod) automatically reverts the outgoing mod's overrides back to your personal
  baseline (`_baseline.json`) and restores your previous profile.
- **Read-only preset with automatic fork:** a mod's `veraprofile.json` is never
  overwritten. Editing one of its settings or Skirmish Game Options automatically forks
  it into a writable copy in your `PlayProfiles/` folder and remembers that copy for
  future launches of that mod.
- **Same safety guarantees:** `veraprofile.json` uses the exact same portable allowlist
  and 128 KiB limit as imported profiles — a mod can never change your game folder,
  account, display/audio devices, language, hotkeys, or `veraui.ini` through it. It is
  also client-only and excluded from multiplayer mod file digests.

## Online and multiplayer matches

Local HUD, widget, visual, and control preferences from your active Play Profile apply
everywhere, including online matches. Skirmish rule settings apply to offline Skirmish;
the shared `[VERA]` rule keys (`SuperweaponLimit`, `TerrainDeformation`,
`BuildingProductionQueue`, `FixOriginalBugs`, and `UnitRebalance`) also seed the initial defaults when
you host a LAN or custom online room (where the host can adjust them in Room Game
Options). `DropshipLoadout` does not: Dropships start off in every new room. Quick Match
always uses standardized rules.

## Files and share codes

The `[VERA]` section of `VERA.INI` stores the choice in `ActiveProfile`.
An empty value or `default` selects Basic. The built-in Advanced profile uses
`@advanced`, so a saved file called `advanced.veraprofile.json` remains distinct.

On upgrade, a previous Full menu preference selects Advanced if you were using
Default. If you had customized Default, Basic retains those overrides.
**Reset Basic** clears them after confirmation. If that profile is active,
it also restores the standard Skirmish rules.

Named profiles take priority. If Classic YR or Skirmish Sandbox was
active, it remains available until you switch away. Choose **Copy Profile**
before switching to keep a copy in the list.

- **Storage folder:** custom profiles are stored as JSON files at
  `<settings_dir>/PlayProfiles/<slug>.veraprofile.json`. (This folder is separate from
  `Profiles/`, which VERA20k uses for portable `VERA.INI` install links.)
- **Sharing (`VP1-…`):** click **Share** to copy a compact `VP1-…` share code
  (deflate-compressed JSON with a 32-bit checksum encoded in URL-safe base64). Click
  **Import** (or press Ctrl+V / Cmd+V outside the text field) to import either a `VP1-…`
  share code or raw `.veraprofile.json` text from the clipboard (desktop builds).
- **Per-superweapon limits:** profiles may include `"superweapon_limits"` mapping
  superweapon IDs to counts (`0`–`20`), matching the **Superweapons** page in Skirmish
  Game Options.
- **Validation limits:** imported profiles accept up to 128 KiB of JSON, 64 KiB for
  reserved `"hud_layout"` data, and 16 KiB of share-code text. Unknown keys are
  ignored, numeric values are clamped to their valid ranges, and non-portable global
  keys are never applied. (`"hud_layout"` is preserved in JSON v1 for compatibility but
  does not modify your local `veraui.ini` layout.)

### JSON v1 structure

```json
{
  "version": 1,
  "name": "My Skirmish",
  "description": "Fast sandbox rules with compact HUD",
  "author": "Player",
  "settings": {
    "SuperweaponLimit": 5,
    "TerrainDeformation": true,
    "ExtraUpgradeCrates": true,
    "CompactSuperTimers": true
  },
  "superweapon_limits": {
    "NukeSpecial": 3
  },
  "visible": {
    "groups": ["match-options", "lobby-tools"],
    "show": [
      "skirmish:SuperweaponLimit",
      "skirmish:ExtraUpgradeCrates",
      "options:ShiftQueue",
      "battle:EditLayout"
    ],
    "hide": [
      "lobby:SeatMenu"
    ]
  }
}
```

Legacy v1 `"skirmish_game_options"` and `"options_menu"` arrays are still accepted on
import and mapped into `"show"` (`skirmish:<Key>` / `options:<Key>`).
