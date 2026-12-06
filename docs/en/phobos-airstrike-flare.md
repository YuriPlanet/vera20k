# Optional Phobos airstrike flare

> **Support status: implemented, optional.** “Optional” means the feature can be turned off at run time by the Phobos switch; it does not mean unported.

This Phobos feature is in every build, the release build too, and plays in a
game whose rules, mode or map hold one of its keys. It colours an airstrike's
target line, its dot and the target's tint per TechnoType. The line also gets
Phobos's depth fix.

Phobos plays when `[General] Phobos=yes`, the Options-screen setting is On, or
one of these keys is present and neither answer turns it off; `[General]
Phobos=no` or Options Off keeps it off. The log names the deciding input, as for
the other Phobos pieces ([Phobos](phobos.md), [Networking](Networking.md)).
`[AudioVisual] LaserTargetColor` is the original's key and does not turn Phobos
on by itself.

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, default 255,0,0
AirstrikeLineZAdjust=0        ; integer, default 0
ColorAddUse8BitRGB=no         ; boolean, default no
AircraftLevelLightMultiplier=1.0 ; float, default 1.0; ordinary aircraft level light
JumpjetLevelLightMultiplier=0.0 ; float, default 0.0; ordinary and deployment Jumpjet light

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd] index, defaults to [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, defaults to [AudioVisual]
```

A colour needs three comma-separated channels from 0 to 255; any other text
leaves the previous value. The TechnoType keys are Phobos `Nullable`s: an
empty, `<default>` or `none` value leaves them to `[AudioVisual]`.
`ColorAddUse8BitRGB=yes` reads `[ColorAdd]` channels as 8-bit RGB;
the default `no` keeps retail's RGB565-magnitude entries.

## Techno tint word

### Buildings, slot animations and Unit deployment

Phobos `BuildingClass_Draw_TintColor` (`0x0043D386`, resuming at
`0x0043D4EB`) and `BuildingClass_Draw2_TintColor` (`0x0043DC1C`, resuming at
`0x0043DD8E`) call `TechnoExt::GetTintColor(pThis, true, true, false)` and
then OR `TechnoExt::GetCustomTintColor`. `GetTintColor` ORs
`TintColorForceShield` when `ForceShielded`, otherwise
`TintColorIronCurtain`; it then ORs the strike owner type's
`TintColorAirstrike`. A building does not take the berserk word.
`AnimClass_Draw_TintColor` (`0x00423420`, resuming at `0x004235D3`) first
checks whether its `OwnerObject` is a Unit whose `DeployAnim` is this anim.
That Unit branch takes `GetTintColor(unit, true, true, true)`, including
berserk, and with `UseNormalLight=no` also replaces the anim's intensity with
`GetDeployingAnimIntensity`. Otherwise it applies the same word to a
building's slot animation, with no berserk part. Stock keeps retail's word:
`ForceShieldColor` while a Force Shield is active, with no Iron Curtain part.

### Unit deployment light

`GetDeployingAnimIntensity` (`src/Ext/Techno/Hooks.Tint.cpp` 47-65) first
splits on `pThis->Locomotor`:

- `JumpjetLocomotionClass` uses `GetJumpjetIntensity`. The level is
  `ScenarioClass::NormalLighting.Level`, replaced in turn by the Lightning
  Storm, PsyDom and Nuke-flash profiles. `GetLevelIntensity` converts
  `GetHeight() / Unsorted::LevelHeight` (`Unsorted::LevelHeight=104` leptons)
  to height levels; when `IsOnBridge` holds, it subtracts four levels from
  the height and adds `4 * level` to the cell intensity. The cell term is
  `GetMapCoords()->Intensity_Normal`. `[AudioVisual] JumpjetLevelLightMultiplier=`
  is a `Valueable<double>` with default `0.0`, also accepting a percentage;
  it scales only `level * currentLevel`.
- Any other locomotor uses only `GetCell()->Intensity_Normal`, with no
  height-level term.

`IsOnBridge` tests cell flags, not the object's `OnBridge` flag: its own
cell's `BridgeHead` (`0x100`) or `BridgeDir` (`0x800`), or the north
neighbour's `BridgeHead`, admits the bridge, but an own `BridgeHead` also
requires the west neighbour's `BridgeHead`. The native flash, curtain,
airstrike and custom intensity stages follow.

### Ordinary aircraft and Jumpjet level light

Three further Phobos hooks replace the same level term on ordinary draws,
not only on a Unit's deployment animation:

- `AircraftClass_DrawIt_LevelIntensity` (`0x4148F4`, resuming at `0x414925`)
  runs for every Aircraft. Its level starts as `NormalLighting.Level`, or
  `Ion` while a Lightning Storm is active; an active PsyDom replaces it with
  `Dominator`, otherwise a fading-in Nuke flash replaces it with `Nuke`.
  `GetLevelIntensity` uses `GetHeight() / 104 * level * [AudioVisual]
  AircraftLevelLightMultiplier` (default `1.0`) and no bridge bonus. The
  native draw resumes and still adds `ExtraAircraftLight`.
- `InfantryClass_DrawIt_LevelIntensity` (`0x51933B`, resuming at `0x51944D`)
  runs only for a Jumpjet Infantry. It uses `GetLevelIntensity` with
  `JumpjetLevelLightMultiplier`, `GetHeight() / 104`, the `IsOnBridge`
  four-level subtraction and `4 * level` bridge bonus. Native then adds
  `ExtraInfantryLight`. The cell term is `GetMapCoords()->Intensity_Normal`;
  VERA uses that physical Location cell for the Jumpjet Infantry palette top,
  not the navigation Cell.
- `UnitClass_DrawIt_LevelIntensity` (`0x73CFA7`, resuming at `0x73D0C3`)
  runs only for a Jumpjet Unit and takes `GetJumpjetIntensity`, including its
  scenario-profile level, bridge term and physical-cell intensity. Native
  then adds `ExtraUnitLight`.

The Unit and Infantry branches no longer take the stock bridge/side/height
arm while these hooks apply. A non-Jumpjet Infantry or Unit and any stock
game keep their existing level light. The ordinary body palette adds the
result to its cell's `Intensity_Normal`; the native shroud clear still runs
after every tint hook and drops the whole colour word.

### Infantry and SHP Technos

`InfantryClass_Draw_TintColor` (`0x518FC8`, resuming at `0x519082`) and
`TechnoClass_DrawObject_TintColor` (`0x706389`) call the same `GetTintColor`.
Infantry and SHP Units admit the berserk word (`GetTintColor(..., true)`);
SHP Aircraft do not (`GetTintColor(..., false)`). The SHP hook also applies
`GetCustomTintValues`; its custom word ORs after the class word. Stock keeps
Infantry's native `BerserkColor` word and gives SHP Units and Aircraft no
class word.

While a SHP Unit or Aircraft draws its disguise,
`TechnoClass_DrawShapeTemp::DisableTint` (`0x7060D6`) makes the intensity hook
(`0x70632E`) skip the curtain and airstrike stages, and the colour hook
(`0x706389`) clears the class and custom word. The native flash stage still
runs. This context belongs only to the SHP draw: voxel and Infantry draws keep
their own hooks, and a water-image or UnloadingClass replacement is not the
disguise body.

### Voxel Technos

`UnitClass_DrawAsVoxel_Tint` (`0x73BF95`, resuming at `0x73C141`) gives voxel
Units the same word with berserk. `TechnoClass_DrawVoxel_TintColor`
(`0x706786`, resuming at `0x7067E4`) gives voxel Aircraft the curtain and
airstrike words without berserk; Units return to the earlier hook. Stock
voxel Units keep the native `IronCurtainColor` and `BerserkColor` words;
stock voxel Aircraft pass no class word. The custom tint word applies in all
four cases.

`RulesExt::InitializeAfterAllLoaded` caches all three `TintColor*` words
through `GeneralUtils::GetColorFromColorAdd`. With
`[AudioVisual] ColorAddUse8BitRGB=yes`, that helper uses
`Drawing::RGB_To_Int`; on the retail RGB565 surface `[ColorAdd]` channels
are 0–255 and the word is `R>>3<<11 | G>>2<<5 | B>>3`. The default `no`
keeps retail's RGB565 magnitudes (`R<<11 | G<<5 | B`).

## Test map

`tests/maps/airstrike.map` is the committed regression fixture; its layout,
failure history and launch command are in `tests/maps/airstrike.md`. Run it:

```powershell
python -m tools.run_test_map airstrike --interactive
```

`python -m tools.run_test_map list` shows it beside the other test maps. The
map keeps the short scenario name `airstrike`; this page's `phobos-airstrike-flare`
name is its documentation URL, not a test map handle.

## Native sites

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` takes its red-to-orange shade
  from a Main `RandomRanged(190,270)` at `0x00705905`. Phobos
  `TechnoClass_DrawAirstrikeFlare_LineColor` (`0x007058F6`) resumes at
  `0x00705976`, past that draw. It draws `RandomRanged(745,1000)` from the
  same stream instead, scales the drawing techno type's `AirstrikeLineColor`
  by it for the lines and keeps the unscaled colour for the dot. It also gives
  the whole line the smaller of its two end depths plus `AirstrikeLineZAdjust`,
  so a line to a lower target no longer clips.
- Retail draws the dot only when the target end is the higher one
  (`0x0070597E`). Phobos `TechnoClass_DrawAirstrikeFlare_DotColor`
  (`0x0070597A`) always draws it.
- A building an airstrike targets ORs the strike owner type's
  `TintColorAirstrike` into its colour word (`BuildingClass_Draw_TintColor`,
  `0x0043D386`). Phobos converts the resolved `LaserTargetColor` with
  `GeneralUtils::GetColorFromColorAdd`, which keeps only the RGB565 case of
  retail's fall-through switch: `31,0,0` gives `0xF800`, not retail's
  `0xFC00`. With `ColorAddUse8BitRGB=yes`, `GeneralUtils::GetColorFromColorAdd`
  takes `Drawing::RGB_To_Int`'s RGB565 shifts instead.

Source: `src/Ext/Techno/Hooks.Airstrike.cpp`, `src/Ext/Techno/Hooks.Tint.cpp`,
`src/Ext/TechnoType/Body.cpp`, `src/Ext/Rules/Body.cpp` and
`src/Utilities/GeneralUtils.cpp`, by Starkku.

## Where VERA20K owns it

- `rules/object_type.rs` and `rules/ruleset.rs`: the keys.
- `rules/ruleset/general.rs`: the `ColorAddUse8BitRGB`,
  `AircraftLevelLightMultiplier` and `JumpjetLevelLightMultiplier` Phobos
  readers and the `[AudioVisual]` colour indexes.
- `sim/airstrike.rs`: `Simulation::airstrike_line_color` and
  `Simulation::airstrike_laser_target_color`, which fall back from the type to
  `[AudioVisual]`.
- `app/presentation/airstrike_lines.rs`: the line and the dot.
- `app/presentation/lighting.rs`: the target's full building word and every
  non-building Techno word: Infantry, SHP Unit/Aircraft, voxel Unit/Aircraft,
  the Unit deployment branch, and the disguise's cleared SHP word, with the
  berserk part only where the hook admits it. Ordinary level light includes
  the Aircraft, Jumpjet Infantry and Jumpjet Unit hooks; Unit deployment light
  includes the Jumpjet level term, the cell's `Intensity_Normal` and the
  `IsOnBridge` bridge bonus.
- `app/presentation/instances/overlays.rs`: the ordinary Anim path that gives
  a Unit's `DeployAnim` its word and deployment light.
- `app/presentation/instances/shp.rs`: the SHP disguise-body decision, the
  Jumpjet Infantry's physical Location light cell, and the `DisableTint` body
  path.
- `rules/color_add.rs`: `ColorAddTable::phobos_word`, including the 8-bit RGB
  conversion.

The building, Infantry, SHP, voxel, ordinary level-light (Aircraft, Jumpjet
Infantry and Jumpjet Unit), Unit deployment (including Jumpjet level/bridge
light) and disguise-SHP words, their Iron Curtain/Force Shield selection and
`ColorAddUse8BitRGB` are implemented; this page has no residual for them.
`ColorAddUse8BitRGB`, `AircraftLevelLightMultiplier` and
`JumpjetLevelLightMultiplier` stay out of the separate multiplayer rules parts
because they are presentation settings read from the already-digested
`[AudioVisual]` rules INI.
