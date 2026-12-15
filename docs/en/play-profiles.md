---
layout: default
title: "Play Profiles"
lang: en
---

# Play Profiles

Play Profiles let you bundle your preferred Skirmish rules, per-superweapon limits,
HUD and widget toggles, visual and control preferences, and optional menu overlays into
named presets you can switch between or share.

## Simple menus vs. Show all VERA options

VERA20k keeps **how much UI you see** separate from **which Play Profile rules you use**:

- **Simple menus (default):** `[VERA] MenuLevel=Simple` keeps menus uncluttered like the
  original Red Alert 2: Yuri's Revenge out of the box:
  - **Main Menu → Options** shows Visual Details, Zoom, Full Screen, **Language** right
    on the main page, Difficulty, Tooltips, Target Lines, See Hidden Objects, Scroll
    Rate, the 3 volume sliders, **Keyboard**, **Profiles**, **Mods** (when a mod is
    installed or active), **Main Menu**, and **`Show all VERA options`**.
  - **Skirmish Setup** shows the original setup screen (player name, 8 rows, map
    preview, 3 sliders, 5 checkboxes, **Start Game**, **Choose Map**, **Back**),
    keeping helper dropdowns, **Setups**, **Switch Layout**, and row numbers (on maps
    with ≤8 starts) hidden until enabled, and showing **Game Options** only when a match
    rule differs from its reference or a profile enables Skirmish rule groups.
  - **In-Game Pause Menu** shows retail's **Game Controls**, **Sound**, **Keyboard**,
    and **Back** (plus **Controls** on Android).
  - **Front-End Esc Menu** shows **Options**, **Exit Game**, **Cancel**, **Full Screen**,
    and **Language**.
- **Show all VERA options (1 click):** tick **`Show all VERA options`** on Main Menu →
  **Options** (`[VERA] MenuLevel=Full`) to unfold every VERA20k page, hardware control,
  Skirmish helper, and in-game settings tab live in place. Only you control this toggle —
  Play Profiles and mods never flip it behind your back.
- **Fine-grained overlays (`Menus`):** any profile can layer coarse **feature groups**
  or individual control **pins** (`groups`, `show`, `hide`) on top of your chosen menu
  level. `Default`'s overlay applies under every profile as *"your menus"*, and another
  active profile layers on top.

## Opening and switching Play Profiles

- **From Options:** open **Options → Profiles** on the main menu to switch, copy,
  customize, or share Play Profiles.
- **Quick switch in Skirmish (when `Skirmish Setup Helpers` / `Profile Switcher` is
  shown, or in Full mode):** use the **Profile** dropdown right on the Skirmish setup
  screen (`Profile: Default`) to switch profiles in two clicks — hovering any entry shows
  its short description in the bottom status strip — or pick **Customize Profiles…** at
  the bottom of the dropdown.

## Built-in profiles

Three starter profiles are always available:

- **Default** (`default`): your normal `VERA.INI` base layer with an empty menu overlay
  so menus stay pure Simple (or pure Full when `Show all VERA options` is ticked).
  Ordinary changes you make in Options or Skirmish stay in `VERA.INI`; you can customize
  its menu overlay or add explicit overrides in **Customize**, click **Copy Profile**
  while it is active to snapshot your current non-default settings into a new custom
  profile, or click **Reset Default** twice to restore standard Default settings.
- **Classic YR** (`classic-yr`): a read-only preset tuned for original Red Alert 2:
  Yuri's Revenge gameplay (original pathfinding, original AI, no extra upgrade crates
  or terrain deformation) with an empty menu overlay so Simple mode matches retail
  without surfacing Classic YR's own rules as extra buttons.
- **Skirmish Sandbox** (`skirmish-sandbox`): a read-only preset for chaotic offline
  Skirmish matches (high superweapon and upgrade crate limits, extra upgrade crates,
  terrain deformation, cheat codes, auto repair, and building production queue) that
  enables the **Skirmish Match Options** and **VERA20k Skirmish Rules** groups so all 17
  Skirmish Game Options controls are available while leaving Main Menu **Options**
  uncluttered.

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
- **Modified match rules are never hidden silently; personal preferences never clutter
  Simple menus:** if a Skirmish match rule (or any per-superweapon limit) differs from
  its reference value (the active profile's explicit value, or stock default), Skirmish
  automatically shows **Game Options** with that rule surfaced even when hidden. Personal
  preferences in `VERA.INI` never auto-surface hidden Options pages onto Simple menus —
  you can inspect or reset any modified preference anytime via **`Show all VERA
  options`** or **Customize → Settings → Filter: Changed**. **Language**, **Keyboard**,
  **Profiles**, and (on Android) touch controls always remain reachable.

## Customizing settings and menu visibility

Choose **Customize** on any profile to open two simple, single-click views:

- **Menus:** lists 9 coarse **feature groups** (**Skirmish Match Options**, **VERA20k
  Skirmish Rules**, **Skirmish Setup Helpers**, **In-Game Pause Menu Extras**,
  **Hardware & Window Controls**, **General**, **Enhancements**, **Experimental**,
  **Extensions**) followed by all 49 individual control pins with clear **Shown** /
  **Hidden** labels reflecting your current menu level (`Simple` or `Full`) plus
  `Default`'s overlay and this profile's overlay. Single-click any row (or press
  **Enter** / **Space**) to toggle it. When pinned Skirmish Game Options span multiple
  pages (or include **Superweapon Limit** with its dedicated final **Superweapons**
  page), Game Options paginates automatically with **Previous** / **Next**, the **Left**
  / **Right** / **Page Up** / **Page Down** keys, and the mouse wheel.
- **Settings:** lists portable gameplay, HUD, visual, and control settings. Settings
  explicitly set by this profile are highlighted with `*`, while settings the profile
  leaves untouched appear muted (**Unchanged** on inactive profiles, or your current
  live value on the active profile). The footer notes whether each setting affects your
  local screen/controls or Skirmish & hosted rooms. Type in the search bar or click
  **Filter: All** to cycle **All → Changed → Skirmish → HUD → Visuals → Controls → All**.
  Click (or press **Enter** / **Space** / **Right Arrow**) to step forward, right-click
  (or press **Left Arrow**) to step backward, and press **Backspace** or **Delete** on a
  selected row to remove an override from the profile (restoring your pre-override value
  if active). Up/Down and Page Up/Down move through the list even while typing; press
  **Tab** to switch focus between the search bar and the list, and press **Esc** to clear
  an active search before leaving Customize.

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
`BuildingProductionQueue`, `FixOriginalBugs`, and `UnitRebalance`) also seed the initial defaults when
you host a LAN or custom online room (where the host can adjust them in Room Game
Options). Quick Match always uses standardized rules.

## Files and share codes

- **Active profile and menu level keys:** `VERA.INI` stores `[VERA] ActiveProfile=`
  (default `default`) and `[VERA] MenuLevel=` (`Simple` or `Full`, default `Simple`).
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
    "groups": ["match-options", "lobby-tools"],
    "show": [
      "skirmish:SuperweaponLimit",
      "skirmish:ExtraUpgradeCrates",
      "options:ShiftQueue",
      "battle:EditLayout"
    ],
    "hide": [
      "lobby:ProfileMenu"
    ]
  }
}
```

Legacy v1 `"skirmish_game_options"` and `"options_menu"` arrays are still accepted on
import and mapped into `"show"` (`skirmish:<Key>` / `options:<Key>`).
