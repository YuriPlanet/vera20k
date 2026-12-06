# Fix Original Gameplay Bugs

VERA plays the original game's bugs as the original does. **Fix Original Gameplay Bugs** fixes
the ones listed below, in Yuri's Revenge and in [RA2 Mode](ra2-mode.md) alike. It is off by
default. On the skirmish screen, press **Game Options** and tick **Fix Original Gameplay Bugs**;
`[VERA] FixOriginalBugs=` in VERA.INI keeps it, and every later game plays it. A LAN or online
room plays its host's box, on the second page of the room's Game Options, and every player's game
must agree on it: the network rules digest covers it. A launcher's network match plays each
player's own box, which the launcher compares. A save keeps the rules it was started with, the
switch included, and a replay records it. Quick Match and co-op campaigns play the original game,
without it.

The box sets `[General] FixOriginalBugs=yes` in the scenario's rules, which the engine fixes read,
and corrects the rules data below in the same place. A map or mode that sets
`[General] FixOriginalBugs=` itself decides the engine fixes, as for any `[General]` key; the data
fixes follow the box alone. A data fix applies only where the rules still hold the retail value,
so a mod that changed one of these keys keeps its own value.

## Engine fixes

Each fix but the last two was already ported for Ares or NPatch games; the switch turns on the
same code without the rest of either extension. The last two are VERA's own: neither extension
fixes them.

| Bug | Original | Fixed | With Ares or NPatch |
| --- | --- | --- | --- |
| Prism Towers hit about 150 times too hard on some maps | `RulesClass::ReadGeneral` passes the modifier it has already multiplied by 100 to `ReadDouble` as the default (`0x0067114F`) and multiplies the result by 100 again (`0x0067116E`). A map or mode whose `[General]` lacks `PrismSupportModifier=` turns retail's 150 into 15000, so each supporting tower adds about 150 times the damage. Retail YR maps with such a `[General]`: Tour of Egypt, DryHeat, DryHeatmw, MountMoras, NearOreF and 13 campaign missions. | A `[General]` without the key keeps the value, as NPatch's fix (#2928). | NPatch plays its own fix. A game whose Rules are read the Ares way keeps Ares's fix (`1005D040`, hook `0x671152`), which divides by 100 before the read. |
| A harvester drives to a far refinery; a team recruits a far member | `ObjectClass::DistanceSquaredXY_To_Object @ 0x005F6500` and its coordinate twin `0x005F6560` square and add in 32 bits. Past about 181 cells on one axis or 128 on a diagonal the sum wraps negative, and the far object reads as the nearest (the dock scan `0x004DEE80`, team recruiting and a team's closest member). | The squares are taken in 64 bits and clamped to `0x7FFFFFFF`, as Ares does. | Ares plays the same fix (`1005C1A0`, hook `0x5F6515`; `1005C240`, hook `0x5F6560`). |
| Cancelling a burst skips the reload | `TechnoClass::Assign_Target` with no target (`0x006FCF5B`) resets the burst index, so stopping a Burst weapon mid-burst lets the next attack fire a fresh burst after only the short gap between shots. Stop does it, and so does Guard (G), whose Area Guard order clears the target first: a unit with a Burst weapon, such as an elite Grizzly, Rhino or Destroyer (`105mmE`, `120mmE`, `155mmE`, `Burst=2`), an Apocalypse (`120mmx`, `Burst=2`) or an IFV (`HoverMissile` `Burst=2`, elite 4), given G and Attack again between its shots fires every 3 to 5 frames (`TechnoClass::GetROF @ 0x006FCFA0`'s mid-burst `RandomRanged(3, 5)`) instead of waiting out `ROF=`. | A mid-burst index survives the cancellation, so the interrupted burst finishes and the full `ROF=` still separates bursts, as NPatch's fix (#2945). This also holds where the engine clears the target itself, as `DistributedFire=yes` does after each shot outside an Attack order (`0x006FF872..0x006FF8EB`), so an elite Aegis Cruiser (`MedusaE`, `Burst=2`) on Guard or moving keeps its bursts too. | NPatch plays the same fix. A game whose Rules are read the Ares way keeps every index (`1005D320`, hook `0x6FCF53`). |
| Selling a Construction Yard and undeploying it at once gives both | `EventClass::Execute` stores an ARCHIVE event's target on an object already selling (`0x004C6DAA` → `Set_ArchiveTarget @ 0x0070C610`), so the yard is both sold and turned back into an MCV. | An object already selling that has no archive keeps none. | Ares plays the same fix (`Networking_RespondToEvent_Selling`, `1005CE40`, hook `0x4C6DDB`). |
| A Harrier or Black Eagle fires twice on one round, the "double shot" | `AircraftClass::Mission_Attack @ 0x00417FE0` charges a round only for state 4's release (`0x0041840E`), which the entry of state 1, 3 or 10 spends; an aircraft's own `DecreaseAmmo` (`0x0041B900`) does nothing. When state 4 refuses the shot because the target is just out of range (`0x00418544`), an aircraft that does not strafe goes to the follow-up state 5, left over from Red Alert. If the target came into range in the one frame between, state 5 fires (`0x004186B6`) without charging the round, and the aircraft keeps it and fires it on its next pass. Timed well, it repeats. Retail: the Harrier (`ORCA`) and the Black Eagle (`BEAG`) in YR and RA2 alike, and YR's MiGs of Boris's airstrike (`BPLN`). The strafing Hornet (`HORNET`) and Osprey (`ASW`) never reach state 5. | State 5's shot charges a round unless state 4's release already did, and the aircraft goes to state 1, whose entry spends it, as after a Fighter's shot from state 4: a Harrier with one round fires once and flies home. The shot, its Scatter and its random draw are unchanged; retail's `CurleyShuffle=yes` already sends the aircraft to state 1. An aircraft with unlimited ammo (`Ammo=-1`) has no round to charge and plays as the original. In a mod, a `Fighter=no` aircraft, whose round otherwise pays for a state-4 shot and its state-5 follow-up, also pays a round for a state-5 shot after a refused state 4, and with `CurleyShuffle=no` such a shot sends it to state 1 rather than back to state 4. | Neither fixes it. |
| A hovercraft given orders that keep reversing it slides into a wall and through it | `HoverLocomotionClass::Process` moves a hover unit along its own steering facing (`0x00514746..0x00514973`) and, when the step reaches another cell, only moves the unit's mark there; only the next cell of its path was asked whether it may be entered (`ProcessMovement @ 0x00514F70` → `UnitClass::Can_Enter_Cell @ 0x0073F0A0`). On a turn of more than 45 degrees `SpeedUpdate @ 0x00515ED0` asks for no speed and the unit brakes by `1 / (HoverBrake × 900)` a frame (1/27 on retail), so it coasts on its old facing for up to about 27 frames into cells nobody asked. Move orders alternating every few frames between two cells behind a wall keep it turning and coasting: an Amphibious Transport (`LCRF`) or an Amphibious APC (`SAPC`) slides into the wall cells, ends up stuck in one or comes out on the other side. Retail: every unit on the Hover locomotor: the Amphibious Transport and the Amphibious APC in YR and RA2, and in YR also the Robot Tank (`ROBO`) and Yuri's Hover Transport (`YHVR`). | Before a step that leaves the unit's cell for a cell other than its path's next one, the unit asks that cell as the original asks the next one. A cell refused outright (a closed gate, a wall or building it could only destroy, or no entry at all: impassable terrain, the map's edge, a tube crossing, or a crate for a computer player's unit), with no unit or infantry in it at the unit's height (ground or bridge deck), is not entered: the step ends at the edge of the unit's own cell, so it slides along the wall, and a unit pinned against it loses its speed. A unit pinned while its path's next cell is no longer beside it plans a new route from where it is. Cells that only other units block are entered as before, and the path's own steps, landing and putting out to water are unchanged. | Neither fixes it. |

No fix applies twice: a game with Ares or NPatch's fixes already on plays that fix once, in the
form the table names.

## Rules data fixes

The same values stand in YR's `rulesmd.ini` and RA2's `rules.ini`; both are corrected the same way.

| Section | Key | Retail | Fixed | Evidence |
| --- | --- | --- | --- | --- |
| `[FlakGuyAAGunE]` (elite Flak Trooper, anti-air) | `Damage` | 8 (rulesmd.ini 24744, rules.ini 17724) | 12 | Balance: with `Burst=2` an elite trooper does less anti-air damage than a veteran (table below). |
| `[FlakTrackAAGunE]` (elite Flak Track, anti-air) | `Range` | 8 (24713, 17693) | 10 | Balance: a rookie's `[FlakTrackAAGun]` reaches 10, so an elite Flak Track's anti-air range fell by 2 cells. |
| `[FlakWeaponE]` (elite Flak Cannon) | `Range` | 10 (24702, 17682) | 12 | Consistency: the rookie `[FlakWeapon]` reaches 12. The Flak Cannon is a building, which seldom gains veterancy. |
| `[SquidPunchE]` (elite Giant Squid) | `Projectile` | `InvisibleAll` (25275, 18121) | `InvisibleLow` | `[SquidPunch]` says why it was changed for the rookie: `Projectile=InvisibleLow ;gs ! Dude! This gives the squid an anti-air weapon! --> was InvisibleAll`. The elite copy was missed, so a veteran squid chased aircraft. |

The Flak changes are a small balance correction of clearly unreasonable retail data, not a
restored original value: an elite Flak Trooper's anti-air gun does less than a veteran's, and an
elite Flak Track's reaches less far than a rookie's. The rule: an elite weapon's burst neither hits
less hard nor reaches less far than the rookie's shot, raised only as far as that needs. Each keeps
`Burst=2` and its other values; the elite Flak Track keeps Damage 20. No Westwood comment or patch
note gives a reason: RA2 and YR carry the same numbers.

Nominal anti-air damage per frame before the target's armour, `Damage × Burst × firepower / (ROF
× ROF multiplier)` with `VeteranCombat=1.1` and `VeteranROF=0.6`. The Flak Trooper's veterancy
brings `FIREPOWER` and `ROF`; the Flak Track's brings `FIREPOWER` and, only when elite, `ROF`:

| Unit | Rookie | Veteran | Elite, retail | Elite, fixed |
| --- | --- | --- | --- | --- |
| Flak Trooper (`FLAKT`) | 0.80, range 8 | 1.47, range 8 | 1.17, range 8 | 1.76, range 8 |
| Flak Track (`HTK`) | 1.40, range 10 | 1.54, range 10 | 2.93, range 8 | 2.93, range 10 |

The nominal figures leave out two delays the game adds: the 3 to 5 frames between a burst's two
shots (`TechnoClass::GetROF @ 0x006FCFA0`'s mid-burst `RandomRanged(3, 5)`) and the 0 to 2
random frames added to `ROF=` before the veterancy multiplier. With them the Flak Trooper plays
about 0.77, 1.43, 0.91 and 1.37 and the Flak Track 1.35, 1.48, 2.28 and 2.28, so a fixed elite
Flak Trooper still fires slightly less anti-air damage than a veteran one.

Other retail elite anti-air weapons also hit less hard per shot than their rookie forms. Their
intent is unclear, and they stay as they are: in YR, the Gattling Tank's (`YTNK`) second and third
anti-air stages (`[AAGattling2E]` Damage 25 against `[AAGattling2]`'s 30, `[AAGattling3E]` 25
against `[AAGattling3]`'s 40).

## Known and left as they are

- `[MGTK]` has `EliteSecondary=MirageGunE` but no `ElitePrimary=` (its weapon moved from
  `Secondary=` to `Primary=`), so a veteran Mirage Tank keeps firing `MirageGun`. Not fixed on
  purpose: an elite Mirage Tank is strong enough already.
- `[ASWLauncher] Range=-2 ; infinite` is intended, as its comment says.
- Engine bugs players report but no one has reproduced in VERA stay out until they are.
