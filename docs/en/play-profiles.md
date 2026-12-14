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

Open **Options → Profiles** on the main menu to switch, customize, or share Play
Profiles.

## Built-in profiles

Three starter profiles are always available:

- **Default** (`default`): matches VERA20k's normal settings with a streamlined
  11-control Skirmish Game Options box (keeping **Tech Level**, **Superweapon Limit**,
  and the per-superweapon **Superweapons** page tucked away unless enabled). It is
  writable; changes you make while it is active are saved into it, and **Reset Default**
  restores its original values.
- **Classic YR** (`classic-yr`): a read-only preset tuned for original Red Alert 2:
  Yuri's Revenge gameplay (original pathfinding, original AI, no extra upgrade crates
  or terrain deformation) with a compact 5-control Skirmish Game Options box.
- **Skirmish Sandbox** (`skirmish-sandbox`): a read-only preset for chaotic offline
  Skirmish matches (high superweapon and upgrade crate limits, extra upgrade crates,
  terrain deformation, cheat codes, auto repair, building production queue, and all
  16 Skirmish Game Options controls pinned).

Editing any read-only built-in profile in **Customize** automatically clones it into a
new writable copy so the built-in preset stays intact. (Custom profiles can be renamed
directly from the profile list.)

## Customizing settings and Skirmish visibility

Choose **Customize** on any profile to open two simple, single-click views:

- **Skirmish Menu:** lists every Skirmish Game Options control on one screen with clear
  **Shown** / **Hidden** labels. Hover any row to read its description, and single-click
  any item (or press **Enter** / **Space**) to show or hide it in Skirmish **Game
  Options**. When pinned controls span multiple pages (or include **Superweapon Limit**
  with its dedicated final **Superweapons** page), Game Options paginates automatically
  with **Previous** and **Next**.
- **Settings:** lists portable gameplay, HUD, visual, and control settings. Type in the
  search bar or click **Filter: All** to filter by group (**Skirmish**, **HUD**,
  **Visuals**, **Controls**), hover any row to read its description, and single-click
  any setting (or press **Enter** / **Space**) to toggle or step through its values.
  Up/Down and Page Up/Down move through the list even while typing; press **Tab** to
  switch focus between the search bar and the list.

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
  `<settings_dir>/PlayProfiles/<slug>.veraprofile.json`. (This folder is separate from
  `Profiles/`, which VERA20k uses for portable `VERA.INI` install links.)
- **Sharing (`VP1-…`):** click **Share** to copy a compact `VP1-…` share code
  (deflate-compressed JSON with a 32-bit checksum encoded in URL-safe base64). Click
  **Import** (or press Ctrl+V / Cmd+V in the profile list) to import either a `VP1-…`
  share code or raw `.veraprofile.json` text from the clipboard (desktop builds).
- **Optional HUD layout:** profiles may include an optional embedded `veraui.ini`
  layout (`"hud_layout"`). Switching to a profile with an embedded layout preserves any
  existing player `veraui.ini` on the outgoing writable profile and applies the new
  layout; switching to one without a layout restores the mod or default layout.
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
