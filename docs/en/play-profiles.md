---
layout: default
title: "Play Profiles"
lang: en
---

# Play Profiles

Play Profiles let you bundle your preferred Skirmish rules, per-superweapon limits,
HUD and widget toggles, visual and control preferences, and which controls appear in
both Skirmish **Game Options** and Main Menu **Options** into named presets you can
switch between or share.

## Opening and switching Play Profiles

- **Quick switch in Skirmish:** use the **Profile** dropdown right on the Skirmish
  setup screen (`Profile: Default`) to switch profiles in two clicks — hovering any
  entry shows its short description in the bottom status strip — or pick
  **Customize Profiles…** at the bottom of the dropdown to jump straight to the
  Profiles screen (clicking **Back** returns to Skirmish).
- **From Options:** open **Options → Profiles** on the main menu to switch, copy,
  customize, or share Play Profiles.

## Built-in profiles

Three starter profiles are always available:

- **Default** (`default`): your normal `VERA.INI` base layer with a clean single-page
  Skirmish Game Options box showing the 4 everyday checkboxes (**Bases**, **Fog of War**,
  **Multi-Engineer**, **Harvester Truce**) and a streamlined Main Menu **Options**
  screen (core Display, Difficulty, UI, Audio, **Keyboard**, **General** with
  **Language** and **Check for Updates**, **Profiles**, and **Mods** — keeping
  **Enhancements**, **Experimental**, **Extensions**, and extra VERA toggles tucked
  away unless enabled or modified). Ordinary changes you make in Options or Skirmish
  stay in `VERA.INI`; you can customize its Skirmish or Options menu or add explicit
  overrides in **Customize**, click **Copy Profile** while it is active to snapshot your
  current non-default settings into a new custom profile, or click **Reset Default**
  twice to restore standard Skirmish and Default settings.
- **Classic YR** (`classic-yr`): a read-only preset tuned for original Red Alert 2:
  Yuri's Revenge gameplay (original pathfinding, original AI, no extra upgrade crates
  or terrain deformation) with a compact 5-control Skirmish Game Options box and
  classic Main Menu **Options** (**Original 4:3 Shape**, **Smooth unit movement**, and
  **Original YR Style** shown; advanced VERA subpages hidden).
- **Skirmish Sandbox** (`skirmish-sandbox`): a read-only preset for chaotic offline
  Skirmish matches (high superweapon and upgrade crate limits, extra upgrade crates,
  terrain deformation, cheat codes, auto repair, building production queue, all 16
  Skirmish Game Options controls pinned, and all Main Menu **Options** pages and extras
  shown).

Editing a read-only built-in profile in **Customize** — or changing a Skirmish Game
Option or an Options setting owned by the active preset — automatically forks it into a
uniquely named writable copy so the built-in preset stays intact. Closing Game Options
without changing anything never creates a copy, and customizing an inactive preset
creates that copy without switching away from your currently active profile. You can
also click **Copy Profile** at any time to duplicate any profile, rename custom
profiles directly from the list, and confirm **Delete** / **Reset Default** with a
deliberate second click.

## Sparse switching and safety rules

- **Personal settings stay intact and profiles stay clean:** every profile is a pure
  sparse overlay backed by a local pre-override baseline (`_baseline.json`). Switching
  profiles never copies unrelated personal settings into outgoing profiles (so **Share**
  only exports keys explicitly in that profile). Whenever an active profile overrides a
  setting, your previous personal value is stored locally and automatically restored
  when you switch to a profile that does not override it (or delete / unset that
  override).
- **Active settings are never hidden silently:** if a Skirmish Game Option (or any
  per-superweapon limit) has a non-default live value, Skirmish **Game Options**
  automatically surfaces that control even when the profile hides it. Likewise, Main
  Menu **Options** automatically surfaces any hidden page or extra control whose live
  `VERA.INI` value differs from stock defaults (outside overrides explicitly owned by
  the active profile), and always keeps **Keyboard**, **General** (**Language** and
  **Check for Updates**), **Profiles**, and **Mods** accessible.

## Customizing settings and menu visibility

Choose **Customize** on any profile to open three simple, single-click views:

- **Skirmish Menu:** lists every Skirmish Game Options control on one screen with clear
  **Shown** / **Hidden** labels. Hover any row to read its description, and single-click
  any item (or press **Enter** / **Space**) to show or hide it in Skirmish **Game
  Options**. When pinned controls span multiple pages (or include **Superweapon Limit**
  with its dedicated final **Superweapons** page), Game Options paginates automatically
  with **Previous** / **Next**, the **Left** / **Right** / **Page Up** / **Page Down**
  keys, and the mouse wheel.
- **Options Menu:** lists all 16 optional Main Menu **Options** pages (**Enhancements**,
  **Experimental**, **Extensions**) and extra main/General controls on one screen with
  1-click **Shown** / **Hidden** toggles. Opening **Customize** from Main Menu
  **Options → Profiles** opens directly to this tab; opening from Skirmish opens to
  **Skirmish Menu**.
- **Settings:** lists portable gameplay, HUD, visual, and control settings. Settings
  explicitly set by this profile are highlighted with `*`, while settings the profile
  leaves untouched appear muted (**Unchanged** on inactive profiles, or your current
  live value on the active profile). The footer notes whether each setting affects your
  local screen/controls or Skirmish & hosted rooms. Type in the search bar or click
  **Filter: All** to filter by group (**Skirmish**, **HUD**, **Visuals**,
  **Controls**). Click (or press **Enter** / **Space** / **Right Arrow**) to step
  forward, right-click (or press **Left Arrow**) to step backward, and press
  **Backspace** or **Delete** on a selected row to remove an override from the profile
  (restoring your pre-override value if active). Up/Down and Page Up/Down move through
  the list even while typing; press **Tab** to switch focus between the search bar and
  the list, and press **Esc** to clear an active search before leaving Customize.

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

## Mod-shipped Play Profiles

A mod can include a recommended Play Profile at `Mods/<YourMod>/veraprofile.json`
using the same JSON v1 format (export or copy any `<slug>.veraprofile.json` from
`PlayProfiles/` and rename it to `veraprofile.json`).

- **Automatic activation on first launch:** the first time you launch a mod that ships
  `veraprofile.json`, VERA20k automatically activates its preset (`mod-default`) and
  places it at the top of the Skirmish **Profile** dropdown and **Options → Profiles**.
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
`BuildingProductionQueue`, and `FixOriginalBugs`) also seed the initial defaults when
you host a LAN or custom online room (where the host can adjust them in Room Game
Options). Quick Match always uses standardized rules.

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
    "skirmish_game_options": [
      "SuperweaponLimit",
      "TechLevel",
      "ExtraUpgradeCrates",
      "TerrainDeformation",
      "AutoRepair"
    ],
    "options_menu": [
      "EnhancementsPage",
      "ShiftQueue",
      "WideMainMenu"
    ]
  }
}
```
