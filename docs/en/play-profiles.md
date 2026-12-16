---
layout: default
title: "Play Profiles"
lang: en
---

# Play Profiles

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

## Saving your own profile

Open **Options → Profiles**, or pick **Customize Profiles…** in the Skirmish
dropdown. Select a profile and choose **Use Profile** to activate it, or
double-click its name. You can also copy, customize, rename, delete, share or
import profiles here.

**Copy Profile** on the active Basic or Advanced profile saves your current
non-default portable settings along with the menu choices. For example, copy
Advanced, open **Customize → Menus** on the copy, hide **Experimental**, then
choose **Use Profile**. The original Advanced profile still shows every page.

- **Basic** and **Advanced** stay available in their original form. Editing one
  in **Customize** creates a personal copy. Changing a setting during ordinary
  play keeps the current profile selected.
- **Custom profiles** can also include particular settings and match rules.
  When you switch, VERA20k restores your previous values for settings the next
  profile leaves alone. It remembers those values locally in `_baseline.json`.
  Sharing exports only settings explicitly saved in that profile.

Each profile controls its own menus. Editing one profile does not change the
others. The profile selector, language and keyboard settings remain accessible.
Android also keeps touch controls available.

## Customizing settings and menu visibility

Choose **Customize** on any profile to open two simple, single-click views:

- **Menus** groups related controls, such as Skirmish Setup Helpers or Hardware
  & Window Controls. Click a group to show or hide all of its controls. You can
  then change individual rows. A count like **3/5** means that three controls
  in the group are visible. **Enter** and **Space** work too. Skirmish Game
  Options splits long lists into pages. Use **Previous** and **Next**, the arrow
  keys, **Page Up** and **Page Down**, or the mouse wheel.
- **Settings** lists portable gameplay, HUD, visual, and control settings. Settings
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
Options). Quick Match always uses standardized rules.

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
      "lobby:SeatMenu"
    ]
  }
}
```

Legacy v1 `"skirmish_game_options"` and `"options_menu"` arrays are still accepted on
import and mapped into `"show"` (`skirmish:<Key>` / `options:<Key>`).
