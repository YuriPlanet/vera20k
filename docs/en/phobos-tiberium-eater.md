# Tiberium eater (`TiberiumEater.*`)

Phobos lets a Foot consume tiberium from cells around it while it runs its
mission, crediting the owner, showing a floating cash label and spawning
animations. The behavior is `FootExt::UpdateTiberiumEater`
(`Ext/Foot/Body.cpp:16-124`), called from the `FootClass_AI` tail
(`Ext/Techno/Hooks.cpp:42-47`, hook `0x4DA54E`). Native order in that tail is
`UpdateWarpInDelay` (VERA20K's temporal prologue), `UpdateTiberiumEater`,
`AmmoAutoConvertActions` then `HealthAutoConvertActions`.

## Keys

| Key | Type | Default |
|---|---|---|
| `TiberiumEater.TransDelay=` | `Nullable<int>` selector | unset (object absent) |
| `TiberiumEater.CashMultiplier=` | `Valueable<float>` | `1.0` |
| `TiberiumEater.AmountPerCell=` | `Valueable<int>` | `0` |
| `TiberiumEater.Cell0=`, `Cell1`, ... | `Nullable<Vector2D<int>>` list | one `(0,0)` cell |
| `TiberiumEater.Display=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.Display.Houses=` | `Valueable<AffectedHouse>` | `all` |
| `TiberiumEater.Display.Offset=` | `Valueable<Point2D>` | `0,0` |
| `TiberiumEater.Anims=` | `ValueableVector<AnimTypeClass*>` | empty |
| `TiberiumEater.Anims.Tiberium0=` ... `Tiberium3=` | `NullableVector<AnimTypeClass*>` | unset |
| `TiberiumEater.AnimMove=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.UnderEMP=` | `Valueable<bool>` | `no` |

`TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:1378-1392`) reads the
nullable `TransDelay` first, outside the optional object: absent, blank,
`<default>` and `none` leave presence unchanged; an explicit value `>= 0`
creates a default object when none exists; an explicit value `< 0` destroys it.
When an object remains or is created, `TiberiumEaterTypeClass::LoadFromINI`
(`src/New/Type/Affiliated/TiberiumEaterTypeClass.cpp:3-47`) reads every other
key with `Valueable` semantics: an absent or invalid read keeps the current
value (a fresh object starts at the defaults above).

- `Cells` reads `Cell0`, `Cell1`, ... until the first unset index beyond the
  current vector length. A set element is stored in leptons as `x * 256,
  y * 256`; `<default>`, blank, `none` and `<none>` read as unset and skip an
  existing slot unchanged, while an unset element past the end ends the scan. The constructor
  starts with one `(0,0)` element.
- `Anims` replaces the list when the key is present. Each
  `Anims.TiberiumN` is a nullable vector: an absent key keeps it, `<default>`
  unsets it (runtime falls back to `Anims`), and any other text stores a new
  list, including an empty one. Unknown animation names are dropped when the
  list is resolved.

VERA20K reads these keys in
`rules::phobos_tiberium_eater::PhobosTiberiumEaterState::apply_pass` and
exposes the optional object as `ObjectType::phobos_tiberium_eater`.

## Behavior

- **Gate and timer.** The hook requires `rules.phobos()` and the type's
  optional object. While `TransDelay != 0`, an in-progress countdown returns
  early; with `TransDelay = 0` the timer is never used. In limbo, deactivated,
  or under EMP the object returns without eating; if a countdown is in progress
  and `UnderEMP=no`, it is delayed by one frame (`StartTime++`). `UnderEMP=yes`
  ignores the deactivated/EMP freeze but not limbo.
- **Cell scan.** For each `Cell%d` offset the foot asks
  `TechnoExt::GetFLHAbsoluteCoords` (VERA's `laser_trail_coordinate`), maps the
  result to a cell and skips missing cells or cells with zero contained
  tiberium value. `tiberiumAmount` is the truncated `contained / Value`
  quotient; `amount` is `min(AmountPerCell, tiberiumAmount)` when
  `AmountPerCell > 0`, otherwise `tiberiumAmount`. The cell is reduced by
  `amount` through the stock tiberium reduction owner.
- **Cash.** The credited value is
  `round(amount * tiberiumValue * (CashMultiplier * (1 + NumOrePurifiers *
  PurifierBonus)))` with single-precision multiplier math and half-away-from-zero
  rounding; the owner receives it through `TransactMoney`. A completed eat also
  sets the active flag even when the rounded value is zero.
- **Floating label.** When `Display=yes` and the label is visible to the local
  player, `FlyingStrings::AddMoneyString` emits a non-zero value at the cell's
  world coordinates with `Z = max(object Z, cell Z)`, `TiberiumEater.Display.Houses`
  and `TiberiumEater.Display.Offset`. The simulation emits the formed `BountyText` with the house
  filter, owner, offset and coordinates; the client `FlyingCredits` channel
  applies the shroud, house-filter and Hidden visual-character checks.
- **Animations.** The list is `Anims.Tiberium<tiberium index>` when set, else
  `Anims`; unresolved names are dropped. An empty list spawns nothing. A list
  of length 1 picks element 0 and a list of length 8 picks
  `[facing]` without an RNG draw, where the native facing is
  `raw = PrimaryFacing.Current().GetFacing<8>(); facing = raw >= 7 ? 0 : raw + 1`.
  Any other length draws `ScenarioClass::Random.RandomRanged(0, count - 1)`
  once. The animation is spawned at the FLH coordinates, owned by the eater's
  owner, and gets `SetOwnerObject` when `AnimMove=yes`.
- **Restart.** After the scan, `active && TransDelay != 0` starts the countdown
  for `TransDelay` frames.

## Where VERA20K owns it

- `rules::phobos_tiberium_eater` holds `PhobosTiberiumEaterType` and the
  cross-pass `PhobosTiberiumEaterState`; `ObjectType::phobos_tiberium_eater`
  exposes the optional object, and rules loading clears it when Phobos is off.
- `Simulation::phobos_update_tiberium_eater` in
  `sim::phobos_tiberium_eater` runs from
  `Simulation::object_ai_visit_one_with_effects` after `techno_ai_shell`
  (Phobos on, non-Structure categories), before the ammo and health
  auto-conversion arms.
- `Seldom::tiberium_eater_timer` stores the countdown in the entity save and is
  folded into the world hash only when non-default. Save layout
  `0xB5A1_0EB6` appends `ProcessedType::phobos_tiberium_eater`,
  `Seldom::phobos_last_weapon_type`, `Seldom::phobos_drop_crate`,
  `Seldom::phobos_drop_crate_type` (both filled `-1`) and
  `Seldom::tiberium_eater_timer` (filled unstarted); older saves migrate with
  the optional object unset, no last weapon, drop-crate overrides unset and an
  unstarted timer. The merged layout `0xEA5A_0CDF` follows both this writer and
  the Phobos warhead writer; the current merged layout `0xBF13_C35D` combines
  it with the upstream bridge and deck-order layouts.
- Digest part `phobos-tiberium-eater-v1` is appended to the end of
  `LATER_PARTS` under the current layout `0xBF13_C35D`, names the
  `TiberiumEater.*` keys and folds every type carrying the optional object
  while Phobos plays.
- Regression tests: `rules::phobos_tiberium_eater_tests` (field reads,
  create/destroy state, layered passes, cell growth and animation lists) and
  `sim::phobos_tiberium_eater::tests` (credit, label, animation picks and RNG,
  timers and freezes, purifier bonus, gating and the AI visit hook).
