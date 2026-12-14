---
layout: default
title: "Play Profiles"
lang: en
---

# Play Profiles

Play Profiles let you bundle your preferred Skirmish rules, HUD and widget toggles,
visual and control preferences, which controls appear in the Skirmish **Game Options**
box, and an optional [`veraui.ini`](interface-layout.md) interface layout into named
presets you can switch between or share.

## Opening Play Profiles

You can open the **Profiles** page from two places:

- **Options → Profiles** on the main menu.
- **Skirmish → Game Options → Profiles** directly from the Skirmish setup popup.

## Built-in profiles

Three starter profiles are always available:

- **Default** (`default`): matches VERA20k's normal settings with a streamlined
  12-control Skirmish Game Options box (keeping **Superweapon Limit** and the
  per-superweapon **Superweapons** button tucked away unless pinned). It is writable;
  changes you make while it is active are saved into it, and **Reset Default**
  restores its original values.
- **Classic YR** (`classic-yr`): a read-only preset tuned for original Red Alert 2:
  Yuri's Revenge gameplay (original pathfinding, original AI, no extra upgrade crates
  or terrain deformation) with a compact 6-control Skirmish Game Options box.
- **Skirmish Sandbox** (`skirmish-sandbox`): a read-only preset for chaotic offline
  Skirmish matches (high superweapon and upgrade crate limits, extra upgrade crates,
  terrain deformation, cheat codes, auto repair, building production queue, and all
  16 Skirmish Game Options controls pinned).

Editing any read-only built-in profile — changing a setting, pinning or unpinning a
control, or capturing a HUD layout in **Customize** — automatically clones it into a
new writable copy so the built-in preset stays intact. (Built-in presets cannot be
renamed directly; use **Duplicate** or **Customize** first.)

## Customizing settings and Skirmish visibility

Choose **Customize** on any profile to open the searchable settings checklist:

- **Search and filter:** type in the search bar to filter by name or description, and
  cycle **Category** between **All**, **Skirmish Rules**, **HUD & Widgets**,
  **Visuals**, and **Controls**. Up/Down and Page Up/Down move through the list even
  while typing; press **Tab** to switch focus between the search bar and the list.
- **Edit values:** click **Toggle Value**, double-click a row, press **Enter** (any
  time), or press **Space** (when the list has focus) to toggle a boolean or step
  through an enum or numeric setting.
- **Pin controls to Skirmish Game Options:** settings that have a Skirmish Game Options
  control show a `[Skirmish]` badge. Click the badge or **Pin in Skirmish** to choose
  whether that control appears in the Skirmish **Game Options** box. When more than 10
  checkboxes are pinned, the popup paginates automatically with **Previous** and
  **Next** controls.
- **Capture or clear HUD layout:** click **Capture HUD** to embed your current player
  `veraui.ini` inside the profile, or **Clear HUD** to remove it. Switching to a
  profile with an embedded layout saves any existing player `veraui.ini` on the
  outgoing writable profile and writes the new layout; switching from a profile with a
  layout to one without one restores the mod or default layout (switching between two
  profiles that carry no layout leaves your existing `veraui.ini` untouched).

## Portable vs. global settings

Only explicitly allowlisted gameplay, HUD, visual, and control preferences live inside
a Play Profile. Machine-local and account settings always stay global in `VERA.INI` and
`Account.json` and are never exported into or overwritten by an imported profile:

- Game, settings, and install folders (`GameDir`, `SettingsDir`, `InstallDir`,
  `InstallId`).
- Online account and identity (`Account.json`, `OnlineName`, `OnlineLocale`).
- Active mod and INI overrides (`Mod`, `[INI]` roots).
- Hardware, audio, and display setup (`Display`, `GraphicsAPI`, `FullScreen`, `VSync`,
  `HighRefreshRateInBattle`, `AudioOutput`, and volume sliders).
- Interface language, keyboard bindings (`[Hotkey]`), `InputDelayTicks`, and
  `SkipUpdate`.

## Online and multiplayer matches

Local HUD, widget, visual, and control preferences from your active Play Profile apply
everywhere, including online matches. Match-rule toggles stored in a profile apply to
offline Skirmish; Quick Match and online multiplayer rooms keep standardized or
host-controlled rules.

## Files and share codes

- **Active profile key:** `VERA.INI` stores `[VERA] ActiveProfile=` (default
  `default`).
- **Storage folder:** custom profiles are stored as JSON files at
  `<settings_dir>/PlayProfiles/<slug>.veraprofile.json`. On desktop platforms,
  **Open Folder** opens this directory. (This folder is separate from `Profiles/`,
  which VERA20k uses for portable `VERA.INI` install links.)
- **Share codes (`VP1-…`):** click **Copy Code** to copy a compact `VP1-…` share code
  (deflate-compressed JSON with a 32-bit checksum encoded in URL-safe base64). Click
  **Paste Code** (or press Ctrl+V / Cmd+V in the profile list) to import either a
  `VP1-…` share code or raw `.veraprofile.json` text from the clipboard (desktop
  builds).
- **Validation limits:** imported profiles accept up to 128 KiB of JSON, 64 KiB of
  embedded `veraui.ini`, and 16 KiB of share-code text. Unknown keys are ignored,
  numeric values are clamped to their valid ranges, and non-portable global keys are
  never applied.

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
  "visible": {
    "skirmish_game_options": [
      "SuperweaponLimit",
      "TechLevel",
      "ExtraUpgradeCrates",
      "TerrainDeformation",
      "AutoRepair"
    ]
  }
}
```

Include `"hud_layout": "..."` with `veraui.ini` text when embedding a custom interface
layout; omit it (or set it to `null`) to leave the layout unset.
