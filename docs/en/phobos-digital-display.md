---
layout: default
title: "Optional Phobos DigitalDisplay"
lang: en
---

# Optional Phobos DigitalDisplay

This Phobos feature is compiled into every build and plays only when the rules
switch is on. It registers `[DigitalDisplayTypes]` and shows numeric unit
information near the health bar. The feature follows Phobos
`DigitalDisplayTypeClass`
(`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`) and
`TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay`
(`src/Ext/Techno/Body.Visuals.cpp`), which run inside
`TechnoClass::DrawHealthBar` at hooks `0x6F65D1` (buildings) and `0x6F683C`
(mobiles). The value mapping lives in `sim::digital_display`; positioning,
visibility and drawing live in `app::presentation::digital_display`.

With retail data the section is absent, the catalog stays empty and stock play
is unchanged; any Phobos key here (a `[DigitalDisplayTypes]` entry, a
`HealthBar.*` switch or a shield key) turns `RuleSet::phobos()` on. The
separate client switch must also be on:

```ini
; RA2MD.INI [Phobos], imported once into VERA.INI by the profile loader
[Phobos]
DigitalDisplay.Enable=yes
```

The switch is read at startup from the player profile (`VERA.INI`, seeded from
`RA2MD.INI` on first run) and defaults to `no`. Changing it needs a restart,
as Phobos reads `RA2MD.INI` once per launch.

```ini
[DigitalDisplayTypes]
0=SOMEDIGITALDISPLAYTYPE

[AudioVisual]
Buildings.DefaultDigitalDisplayTypes=          ; List of DigitalDisplayTypes
Infantry.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Vehicles.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Aircraft.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise=true      ; boolean

[SOMEDIGITALDISPLAYTYPE]
InfoType=Health                 ; Health|Shield|Ammo|MindControl|Spawns|Passengers|
                                ; Tiberium|Experience|Occupants|GattlingStage|ROF|
                                ; Reload|SpawnTimer|GattlingTimer|ProduceCash|
                                ; PassengerKill|AutoDeath|SuperWeapon|IronCurtain|
                                ; TemporalLife|FactoryProcess
InfoIndex=0                     ; integer
Offset=0,0                      ; x,y
Offset.ShieldDelta=             ; x,y
Align=right                     ; left|center/centre|right
Anchor.Horizontal=right         ; left|center/centre|right
Anchor.Vertical=top             ; top|center/centre|bottom
Anchor.Building=top             ; top|lefttop|leftbottom|bottom|rightbottom|righttop
Percentage=false                ; boolean
HideMaxValue=                   ; boolean; unset means yes for Infantry
VisibleToHouses=all             ; none|owner/self|allies/ally|team|enemies/enemy|
                                ; neutral|all
VisibleToHouses.Observer=true   ; boolean
VisibleInSpecialState=true      ; boolean
ValueScaleDivisor=              ; integer; unset means 1, or 15 with ValueAsTimer
ValueAsTimer=false              ; boolean
ShowType=cursorhover,selected   ; cursorhover|selected|idle|all
Text.Color=0,255,0              ; r,g,b
Text.Color.ConditionYellow=255,255,0
Text.Color.ConditionRed=255,0,0
Text.Background=false           ; boolean
Shape=                          ; .shp filename; unset draws game-font text
Palette=palette.pal             ; .pal filename for Shape
Shape.Spacing=                  ; x,y; unset means 4,-2 for buildings, 4,0 otherwise
Shape.PercentageFrame=false     ; boolean

[SOMETECHNO]
DigitalDisplay.Disable=false    ; boolean
DigitalDisplayTypes=            ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise= ; boolean; unset inherits [AudioVisual] (true)
HealthBar.Permanent=false       ; boolean; keep the health bar and idle displays on
HealthBar.Permanent.PipScale=false ; boolean; idle permanent scale pips and group number
HealthBar.Hide=false            ; boolean; hide health bar, shield bar, digital display and building select box
HealthBar.HidePips=false        ; boolean; hide health pips on buildings and mobiles
```

## Value source

`sim::digital_display::values_for_display` is the single owner of the mapping
from an info type to `(value, maximum)`; it only reads retained state. The
presentation skips a display when the value is negative or the maximum is not
positive, matching Phobos.

- Health reads the entity health and the type's `Strength`.
  `DigitalDisplay.Health.FakeAtDisguise` replaces the maximum with the
  disguised type's `Strength` and scales the current value when the viewer is
  not allied with the owner.
- Shield reads the Phobos shield points and type `Strength`; a broken,
  non-respawning shield draws nothing. The shield chain is compiled into every
  build and gated by the same `RuleSet::phobos()` switch as this page.
- Ammo, Passengers, Tiberium, Occupants and Experience read the existing ammo,
  cargo, storage, garrison and veterancy owners (`VeteranRatio * Cost`, with
  twice that as the maximum).
- MindControl reads the capture manager's count and `MaxControlNodes`.
- Spawns reads alive / docked / launching counts. Launching is alive minus
  docked, the Phobos `CountLaunchingSpawns` category. SpawnTimer scans the
  `Regenerating` slots and keeps the smallest nonzero remaining time.
- GattlingStage/GattlingTimer read the shared gattling state and the type's
  `WeaponStages` thresholds (elite stage table when elite).
- ROF and Reload read the rearm and ammo-reload timers. Reload falls back to
  `Reload=`/`EmptyReload=` when the timer has no duration.
- ProduceCash, SuperWeapon, IronCurtain and FactoryProcess are building-only.
  SuperWeapon selects `SuperWeapon`, `SuperWeapon2` or the Ares
  `SuperWeapons=` list by `InfoIndex`, then reads the owner's charge timer.
- TemporalLife reads `WarpRemaining` from the chain head's temporal link and
  uses `Strength * 10` as the maximum.
- `PassengerKill` reads the running `PassengerDeletion.Rate=` countdown and
  `AutoDeath` reads `AutoDeath.AfterDelay=` while its clock runs, otherwise the
  current and maximum ammo when `AutoDeath.OnAmmoDepletion=yes`. A row is
  absent until its chain has state that the type can show.

## AutoDeath and PassengerDeletion

Both gameplay chains compile in every build. Their type keys are read through
the Phobos reader, so any of them also opens `RuleSet::phobos()`.

`AutoDeath.Behavior=` (`Ext/Techno/Body.Update.cpp:138-255`) runs inside
`TechnoExt::OnEarlyUpdate` after `ApplyMindControlRangeLimit`. The order is:
limbo gate, a latched `ShouldBeDead`, an empty magazine when
`AutoDeath.OnAmmoDepletion=yes`, a positive `AutoDeath.AfterDelay` countdown,
then `PlayerPowerState`, `PlayerMoney.Max/Min`, `TechnosDontExist` and
`TechnosExist`. The first visit starts the countdown even when another test
kills earlier. `kill` applies `C4Warhead` damage to the object itself; `sell`
runs the ordinary sale; `vanish` removes it after spawning one
`AutoDeath.VanishAnimation=` entry. The first successful Unlimbo registers a
typed object in `ScenarioExt::AutoDeathObjects` (`Ext/House/Hooks.cpp:185-207`);
every bomb-list step visits each registered object that is not in logic
(`Ext/Scenario/Body.cpp:101-110`). UnInit, a type conversion that clears the
behavior and a completed death remove the registration. `OnOwnerChange` latches
death through `TechnoClass::Captured` (`Ext/House/Hooks.cpp:210-258`), and a
transport owner change with `AllowLimboed=no` cancels it.

`PassengerDeletion.Rate=` (`Ext/Techno/Body.Update.cpp:261-448`) runs in
`TechnoExt::OnEarlyUpdate` before `ApplyMindControlRangeLimit`. Limbo always
pauses its countdown; deactivation and EMP pause it unless
`PassengerDeletion.UnderEMP=yes`. Each countdown completes by unlinking the
last eligible passenger in cargo order, playing `ReportSound=`, spawning
`Anim=`, refunding `Soylent` credits and re-picking a gunner. `Rate.SizeMultiply`
rounds the passenger's `Size` half up; `UseCostAsRate` uses `Cost * CostMultiplier`
capped by `CostRateCap`.

```ini
[SOMETECHNO]
AutoDeath.Behavior=               ; kill|vanish|sell; unset disables
AutoDeath.AfterDelay=0            ; integer; 0 means no countdown
AutoDeath.OnAmmoDepletion=false   ; boolean
AutoDeath.PlayerPowerState=none   ; none|full/normal|low/consumer
AutoDeath.PlayerMoney.Max=-1      ; integer; -1 disables this bound
AutoDeath.PlayerMoney.Min=-1      ; integer; -1 disables this bound
AutoDeath.TechnosExist=            ; TechnoType list
AutoDeath.TechnosExist.Any=yes     ; boolean; no requires all listed types
AutoDeath.TechnosExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosExist.AllowLimboed= ; boolean; unset uses [CombatDamage]
AutoDeath.TechnosDontExist=        ; TechnoType list
AutoDeath.TechnosDontExist.Any=no  ; boolean; no requires none to exist
AutoDeath.TechnosDontExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosDontExist.AllowLimboed= ; boolean; unset uses [CombatDamage]
AutoDeath.OnOwnerChange=no         ; boolean; master for both directions
AutoDeath.OnOwnerChange.HumanToComputer= ; boolean; unset uses the master
AutoDeath.OnOwnerChange.ComputerToHuman= ; boolean; unset uses the master
AutoDeath.OnOwnerChange.IgnoreRevertOnExit= ; boolean; unset uses [CombatDamage]
AutoDeath.AllowLimboed=             ; boolean; unset uses [CombatDamage]
AutoDeath.VanishAnimation=          ; AnimType list

PassengerDeletion.Rate=0            ; integer; 0 disables the explicit rate
PassengerDeletion.Rate.SizeMultiply=yes ; boolean
PassengerDeletion.UseCostAsRate=no   ; boolean
PassengerDeletion.CostMultiplier=1.0 ; float
PassengerDeletion.CostRateCap=       ; integer; unset means no cap
PassengerDeletion.AllowedHouses=all  ; AffectedHouse
PassengerDeletion.DontScore=no       ; boolean
PassengerDeletion.Soylent=no         ; boolean
PassengerDeletion.SoylentMultiplier=1.0 ; float
PassengerDeletion.SoylentAllowedHouses=enemies ; AffectedHouse
PassengerDeletion.DisplaySoylent=no   ; boolean
PassengerDeletion.DisplaySoylentToHouses=all ; AffectedHouse
PassengerDeletion.DisplaySoylentOffset=0,0 ; x,y pixels
PassengerDeletion.ReportSound=        ; sound name
PassengerDeletion.Anim=               ; AnimType list
PassengerDeletion.UnderEMP=no          ; boolean

[CombatDamage]
AutoDeath.AllowLimboed=true
AutoDeath.TechnosExist.AllowLimboed=false
AutoDeath.TechnosDontExist.AllowLimboed=false
AutoDeath.OnOwnerChange.IgnoreRevertOnExit=false
```

`AutoDeath.Behavior=` alone therefore draws nothing: the clock, ammo row or
death only appear when the type also sets `AfterDelay`, `PlayerPowerState`,
`PlayerMoney.*` or a techno list.

## Position and drawing

- Mobile positions use `GetFootSelectBracketPosition`: an 8-pip Infantry or
  17-pip mobile rectangle, then `Anchor.Horizontal`/`Anchor.Vertical`.
  Buildings use `GetBuildingSelectBracketPosition`: the projected Dimension2
  edge and hexagon vertex from `Anchor.Building`.
- `PixelSelectionBracketDelta` and the shield type's `BracketDelta` apply to
  both branches. `Offset`, then `Offset.ShieldDelta` (or the Shield info
  type's default `0,-10`), then the building `Top`/`LeftTop` adjustments
  follow.
- `HealthBar.Hide=` returns at `0x6F64A9` before the health pips, the shield
  bar, both DigitalDisplay hooks and the selected-building bracket, so a type
  with it shows no health strip, no admitted display and no bracket.
  `HealthBar.HidePips=` skips health pips on buildings and mobiles; Phobos
  returns after the shield bar and DigitalDisplay hooks, so shield bars and
  displays stay. An idle
  `HealthBar.Permanent=` object keeps its health pips; without
  `HealthBar.Permanent.PipScale=` it hides the extra scale pips and control
  group number, and with it shows them again.
- Text uses GAME.FNT, `FullShadow`, an optional black background and the
  green/yellow/red `Text.Color` triplet selected by health ratio. The Top
  anchor subtracts the native 12px text height plus 4px when a shield exists.
- `Shape=` digits use raw (non-centered) SHP draws. Digits are frames 0-9
  (green), 10-19 (yellow) and 20-29 (red); separators start at 30/32/34. Right
  alignment reverses the character order and spacing as Phobos does.
  `Shape.PercentageFrame=yes` instead draws one frame mapped from the ratio.
  The catalog keeps every non-empty `Shape=` in pass order and the loader tries
  the newest name first, so a later file that fails to load keeps the earlier
  image, matching Phobos's retained `SHPStruct*`; only when none loads does the
  display fall back to text.

## Where VERA20K owns it

- `rules/digital_display.rs` — the `[DigitalDisplayTypes]` catalog, enum
  spellings, defaults and `[AudioVisual]` globals.
- `rules/object_type.rs` — `DigitalDisplayTypes=`, `DigitalDisplay.Disable=`,
  `DigitalDisplay.Health.FakeAtDisguise=`, `HealthBar.Permanent=`,
  `HealthBar.Hide=`, `HealthBar.HidePips=` and
  `HealthBar.Permanent.PipScale=`.
- `rules/native_processing.rs` / `rules/ruleset.rs` — ordered per-pass read,
  immutable projection, config hash and list resolution. The catalog is read
  in every build; its keys, read through the Phobos reader, turn the runtime
  switch on.
- `sim/digital_display.rs` — the read-only value projection.
- `app/presentation/digital_display.rs` — CanShow, anchors, formatting and
  text/SHP emission.
- `app/presentation/render/*` — status-run transport and the font/custom-SHP
  materials; `render/selection_overlay.rs` loads the custom SHPs once per match.
- `app/persistence/phobos_settings.rs` — the `[Phobos]` client switches.
- `app/presentation/ui_overlays.rs` — the building health-bar geometry, the
  foot select bracket, the `HealthBar.Permanent=` admission and the three
  health-bar visibility switches, shared with the health and shield bars.
- `rules/phobos_shields.rs` / `sim/shield.rs` — the `[ShieldTypes]` catalog,
  shield state, damage absorption, persistence and hash. Both are compiled in
  every build and gated by `RuleSet::phobos()`.
- `rules/phobos_auto_death.rs` / `sim/auto_death.rs` — AutoDeath settings, the
  `ShouldBeDead` latch, the countdown and the scenario sweep.
- `rules/phobos_passenger_deletion.rs` / `sim/passenger_deletion.rs` — the
  passenger countdown, deletion, soylent refund, gunner re-pick and effects.

DigitalDisplay itself adds no simulation state: it is rules plus drawing. The
shield points it reads belong to the separate shield owner, whose state is
saved and hashed by that owner. The DigitalDisplay catalog, the `[AudioVisual]`
default lists and every per-type binding are hashed under
`phobos-digital-display-v1` only when a DigitalDisplay value that can change a
display is authored. The four `HealthBar.*` switches are hashed under
`phobos-health-bar-v1`, and shield types and bindings under
`phobos-shield-types-v1`; stock games keep their old digest. AutoDeath and
PassengerDeletion settings hash under `phobos-auto-death-v1` and
`phobos-passenger-deletion-v1` only when a type authors them; their per-object
timers and latch hash as `phobos-auto-death-timer-v1`,
`phobos-should-be-dead-v1` and `phobos-passenger-deletion-timer-v1`, and the
registered object list as `phobos-auto-death-objects-v1`.

## Residuals

- The permanent admission reuses VERA's health-strip gate rather than
  reproducing every branch order at `0x6F5E37`. The visible consequence the
  source consequences are matched: a permanent bar survives idle, the native
  shroud test still runs, and the disguise test is bypassed as the source
  jump does.
- `AutoDeath.OnOwnerChange.IgnoreRevertOnExit` reaches its revert branch
  only through Phobos `Passengers.SyncOwner` (`Ext/Techno/Hooks.Transport.cpp`);
  VERA has no SyncOwner owner, so that latch is currently always false. The
  rest of the owner-change keys are live.
- Phobos limbo-delivered superweapon buildings register in
  `ScenarioExt::AutoDeathObjects` and start their countdown at delivery
  (`Ext/SWType/FireSuperWeapon.cpp:161-168`); VERA has no limbo-delivery
  superweapon owner, so that registration is absent with it.
- `PassengerDeletion` refunds through VERA `Simulation::house_cost_factors`.
  The Phobos restricted factory-plant multiplier is part of that owner in
  Phobos but has no VERA owner yet, so a house with a restricted plant can
  refund a different amount until that chain lands.
- VERA has no foot select-box owner to gate: Phobos `0x6D9076` also
  applies `HealthBar.Hide` to a selected mobile, and the building select box
  already follows it, but mobiles draw no VERA box of their own.
- Ares-only `SuperWeapons=` names are available only in a game read the Ares
  way ([Ares](ares.md)). `InfoIndex` 3+ draws nothing in any other game.
- Tiberium amounts sum each whole bale's `Value=` from VERA's `Storage` owner;
  fractional native float slots and mixed fractional holds are absent.
- The constructor’s `VisibleToHouses` default is `All`. The shipped Phobos
  documentation shows `owner` in its example, but the source constructor is
  authoritative here.
- Custom `Shape=` frame origins are applied as stored (non-centered), matching
  `BlitterFlags::None`; a shape authored for centered draws may sit differently.
- `ValueAsTimer` shape separators use the `%` sign frame: Phobos
  `ShapeTextPrinter::SignSequence` has no `:`, and the extra-frame base is
  selected by health colour, not by symbol. A shape that reserves a separate
  `:` band from the UI document will not draw it. Source is authoritative over
  the document for this quirk.
