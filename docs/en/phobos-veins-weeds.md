# Veinholes and weeds

Phobos turns Yuri's Revenge's dormant Tiberian Sun vein code back on. VERA
reads the same keys in every build; with retail data nothing changes.

## Weeder harvesting and storage

- `[VehicleType] Weeder=yes` lets a unit harvest veins like a harvester
  harvests ore: the cell must be `LandType::Weeds` with a `IsVeins=yes` overlay
  whose `OverlayData` is at least `0x30`. A weeder's load rate is
  `HarvesterLoadRate * 3`, and it carries two units per animation cycle
  (`UnitClass::Harvest_Ore_Tick @ 0x0073D450`).
- The scan uses `Search_For_Weed @ 0x004DD150`: the innermost ring, last cell
  wins, instead of the ore scan's first.
- `[BuildingType] Weeder=yes` buildings accept weeders at their dock and pay
  the load into the owner's weed store; the capacity is
  `[General] WeedCapacity=` per House, not per building.
- Weeder vehicles can chrono-move like a chrono miner.

The sidebar total is drawn by the third branch of
`CreditsClass_GraphicLogic_HarvesterCounter @ 0x4A25E0`: the bare number at the
sidebar midpoint `+50` on X and row 2 on Y. It is gated by
`uimd.ini [Sidebar] WeedsCounter.Show=` (default no) and
`[Phobos] ShowWeedsCounter=` (default yes), and positioned by
`[<SIDE>] Sidebar.WeedsCounter.Offset=` / `.Color=`.

## Weed-charged superweapons

`[SuperWeaponType]`:

- `UseWeeds=` (default no) charges the Super from the owner's weed store
  (`SuperClass_AI_UseWeeds`, hook `0x6CBD2C`).
- `UseWeeds.Amount=` (default `[General] WeedCapacity=`) is consumed once per
  charge.
- `UseWeeds.StorageTimer=` (default no) shows the store percentage in the
  sidebar timer.
- `UseWeeds.ReadinessAnimationPercentage=` (default 0.9) drives the
  almost-ready animation stage; below the amount the timer rests at 15 frames
  once the store reaches this fraction, and 915 frames below it.
- `ShowTimer=` is forced off for a weed-charged Super, as Phobos does, so a
  mod's `ShowTimer=yes` cannot make it draw a recharge countdown.

`Type=ChemMissile` no longer exists; a Chem Missile can be rebuilt from an
ordinary Super with these keys.

## Veinholes

One `[TerrainType] IsVeinhole=yes` instance (retail `VEINTREE`) is created for
every overlay whose `IsVeinholeMonster=yes`, with health from the type's
`Strength=`. The TS monster is not a Cell occupier: it owns its vein cells
through a separate index.

`[General]`:

- `VeinholeGrowthRate=` and `VeinholeShrinkRate=` are the base frame intervals;
  each step resets the timer to the rate plus `Random(0, rate/2)`.
- `MaxVeinholeGrowth=` caps the recorded growth count and mature vein count,
  leaving the stock 40/100-cell headroom in the gate.
- `VeinDamage=` is the damage each eligible cell occupier takes every even
  scenario frame from the vein attack animation. The TS constructor defaults to
  `2`; retail `[General]` writes `0`, so only a mod that raises it deals damage.
- `VeinholeTypeClass=` names the TerrainType backing the monster (default
  `VEINTREE`).

`[CombatDamage] VeinholeWarhead=` plus `[Warhead] Veinhole=yes` is the only
damage that can hurt the monster itself. A warhead without `Veinhole=yes` is
ignored, regardless of `Wood=` or `Immune=`. At zero health `Destroy_Monster`
turns the centre and its 5x5 box into a plain `VEINS` patch, then builds the
shrinking queue from the mature cells the monster owns. Growth stops; each
shrink step removes one stage, cells still connected to a solid neighbour fall
back to their young connecting frame, and an isolated cell loses its overlay.
When the queue is exhausted the remaining patch and the centre are cleared.

`[AudioVisual] VeinAttack=` names an animation that must also be listed under
`[Animations]` and carry `IsVeins=yes`. It is spawned on a mature, flat vein
cell with a grounded occupier when an object is unlimboed onto it
(`ObjectClass::Unlimbo` walks the occupy list), when movement arrives there,
and when each `Place_Veins` finishes painting (immediately, not at tick end);
every eligible occupier gets its own animation. Its own AI damages every
occupier with `GetHeight() <= 5` on even frames. `ImmuneToVeins=yes` or the
`VEIN_PROOF` veteran/elite ability skips that occupier.

The growth pass starts from authored `IsVeins=yes` cells within the monster's
5x5 box, claims the connected patch, and thickens young cells or expands into
`Can_Place_Veins` cells. Each new solid cell recomputes the four-bit
`Get_Vein_Frame` mask of its cardinal neighbours and paints their young
connecting frames, so the patch joins up on screen. Flat cells write mature
data `0x30..0x32`; the four standard direction ramps (`Ramp <= 4`) write
`2*Ramp + Random&1 + 0x33` and do not paint their neighbours. A map that places
only the `VEINHOLE` overlay, or only complete veins with no young cell to
thicken, has nothing to grow from. Retail YR comments out its `VEINS` entry, so
retail maps stay inert unless a mod restores the three fixed overlay indices
(126 `VEINS`, 167 `VEINHOLE`, 178 `VEINHOLEDUMMY`). Without `IsVeins=yes` on
126, VERA leaves that overlay untouched and creates no monster runtime.

Drawing and selection: the monster loads the fixed `VEINHOLE.<theater>` SHP
(`DisplayClass_ReadIni_LoadVeinholeArt @ 0x4AD097`) and draws it centred 49 px
above the cell, using the shape frame its `StageClass` mouth selects. Frame 0
is forced while the cell is fogged (`VeinholeMonsterClass::Draw_It`). It is not
in any cell occupancy list, but registers its own point-pick anchor at `drawpoint.Y + 49` (the cell
anchor before the shape's lift)
(`VeinholeMonsterClass::Add_To_Selectables @ 0x6D4656`). Retail YR ships no
`VEINHOLE.SHP` and comments out `[VEINHOLE]` in `artmd.ini`, so a mod must
supply the TS shape before the mouth is visible. A save that carries the
`VEINHOLE` overlay but no runtime instance gets one rebuilt through the same
path a fresh map uses.

The mouth runs the native `Control.Graphic_Logic` stage clock at rate 4:
`IDLE` breathes through its frame table and, once per loop, has a 0.4% chance
to open and close again. A grounded occupier within the native 5×5
`Is_Something_Nearby` box raises `ALERT`; the alert pose returns to `IDLE`
when the box empties. A non-lethal hit sets `ATTACKING` and starts the
eight-second `LogicTimer` (`8 * TICKS_PER_SECOND`). While `ATTACKING`, the
held-open frame 11 emits one `GasCloudM1` particle per hold at cell height
`+400`, with a random horizontal drift of magnitude 8 and `GasDrift.Z = 12`;
the mouth returns to `IDLE` when the timer expires and the last puff ends.
Death requests the `DYING` pose, and the monster raises `IsDead` and runs
`Destroy_Monster` only when that pose reaches its last stage.

`IsAnimAttached` is one persisted bit per cell, as native's `CellClass` field
is. `Trigger_Veins` sets it after spawning the vein attacks for a cell and
refuses to spawn again until it clears. Only a `Limbo` of an `IsVeins`
animation clears the cell's bit; any other animation leaving the cell leaves
it set. As in native, the first `IsVeins` animation to leave clears the bit
even if another remains attached.

Residual: the shrink queue orders by squared distance, which preserves native
farthest-first order for map-sized deltas. A shape frame the atlas does not
carry falls back to frame 0.

