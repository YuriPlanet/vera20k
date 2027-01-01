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

## The fixes at a glance

This overview groups related fixes together. The tables below explain each bug, what changes
when the option is on and where the fix came from.

### Combat

- Dreadnought missiles no longer hang at the map edge
- Missiles no longer chase departing aircraft
- Carrier planes no longer chase across the map
- Paratroopers try nearby clear ground when the drop zone is crowded
- No 150x Prism Tower damage on some maps
- Cancelling a burst no longer skips the reload
- Unfinished Prism Towers give no support
- Garrison kills credit the right soldier
- Troops clearing a garrison get credit for the defenders they kill
- Chrono Legionnaires gain experience only once
- Dominator, gas and fire kills are credited
- Crashing aircraft neither fire nor draw fire
- Stray anti-air shots spare the airfield
- Ships recover when their Giant Squid dies
- Radiation kills a soldier only once
- A deployed Desolator can't stack radiation without bound by force-firing the ground
- Beams use the weapon that fired
- Dogs and Terror Drones can't fire at water
- Subs and Dolphins can't fire at shore trees
- Units stop firing at destroyed walls
- Units driving onto a bridge keep their target
- Captured buildings are spared fire and C4
- Night Hawks from off the map can be shot
- Harriers and Black Eagles don't double-shoot
- Twin-barrelled vehicles alternate barrels
- Elite flak units are no longer weaker
- Elite Giant Squids no longer chase aircraft
- Weapon selection accounts for a secondary IsLocomotor warhead and tanks in Tank Bunkers

### Units

- Magnetron beams end out of range
- Stop makes a Magnetron drop its target
- A Magnetron's hold ends when its firer's target changes, not on idle
- Lifted vehicles keep their speed, silently
- Ships killed while held above water explode instead of sinking
- A Hover craft lifted off a bridge stays selectable
- Lifting an unloading vehicle no longer leaves it stuck
- Crashable vehicles killed in a Magnetron beam crash
- Magnetrons can't lift tanks out of bunkers
- Harvesters find the nearest refinery on huge maps
- Hover harvesters no longer park at the factory
- Slaves freed without a killer join the right side
- MCVs lose no health when deploying
- Aircraft shot down off the map are removed
- Stop no longer strands boarding passengers
- Stopped aircraft keep their landing pad
- Stop no longer calms berserk units
- Guard no longer affects enemy harvesters
- Terror Drones stay with their host when it moves
- Terror Drones crash when their aircraft host is shot down
- Warps leave no invisible blocked cells
- Amphibious units warped onto water float
- Falling or warping vehicles can't deploy
- Undeployed soldiers react at once
- Transports no longer unload at refineries
- Hovercraft no longer slide through walls
- Trees no longer block other players' infantry
- Passengers escape a Night Hawk lost on the ground

### Buildings

- A sold Construction Yard gives no extra MCV
- Frozen Construction Yards stop building
- A lost MCV no longer prevents defeat
- No warp from a lost or unpowered Chronosphere
- Shipyard rally points stay on water
- Unfinished War Factories hold their vehicles
- Captured War Factories release their vehicle
- RA2: tanks don't get stuck in War Factories
- A blocked garrison stays inside alive
- Engineer capture ends mind control
- Airfields reload properly on attack loops
- Newly built Psychic Sensors detect units
- Secret Labs grant every available technology before repeating one
- Sold buildings release their crew only once
- Tanks leave Tank Bunkers properly
- Service Depots repair only what is on the pad
- Buildings under fog draw and update correctly
- Tank Bunker pads draw completely
- Tank Bunker walls no longer cover the next building
- Construction Yards keep their corners next to cliffs
- See Hidden Objects marks defense turrets behind buildings

### Computer players

- Computers keep building harvesters
- Computers first fight their nearest enemy
- Friendly fire no longer counts as a base attack
- Soviet computers build Nuclear Reactors
- Damaged tanks no longer drive to Shipyards
- Units don't switch between equal attackers

## Engine fixes

Each fix was already ported for Ares, NPatch or Phobos games, with the following exceptions.
VERA has its own fixes for remote Service Depot repairs, the airfield attack loop, the
Dreadnought missile that flies past its target, off-centre tanks leaving a Tank Bunker
or an RA2 War Factory, the Tank Bunker wall drawn over the building beside it,
the passenger stopped under a transport, the refinery accepting
a transport, the slaves freed by a hit that has only a house behind it,
the warp after losing the last Chronosphere, the carrier recall,
the paratroopers dropped beside a crowd,
the aircraft double shot, the hover wall slide, the unit that drops its target as it drives onto a bridge,
the hover harvester parked at its War Factory, the Jumpjet that flies into
the map, the captured War Factory and the building frozen in fog. For the two-barrelled
vehicle's single shots, VERA uses a narrower form of NPatch's fix. Missile aim uses a narrower
form of the Phobos fix. The switch turns on the same code without the rest of those extensions.

Until this box existed, VERA played the last three fixes in the table in every game. They now follow
the box like the rest, so a game without it plays the original: a captured War Factory keeps its
vehicle, a Night Hawk shot on the ground kills its passengers, and a two-barrelled vehicle fires
its single shots from one barrel. `[General] AlternateSingleBurstUnitSides=yes` or `=no`, written in
a mod's rules or a map, still decides the last one, as before; without it the box decides.

Saves and replays from before this change carry no box, so they load and play these three as the
original does. A replay recorded while VERA played them in every game can therefore go out of
sync once one of them comes into play; such replays are not converted. A save or replay whose
rules set `AlternateSingleBurstUnitSides=yes` plays that key as before and loads as before.

| Bug | Original | Fixed | With Ares, NPatch or Phobos |
| --- | --- | --- | --- |
| A Dreadnought missile flies past its target and hangs at the map edge | `RocketLocomotionClass::Process @ 0x006622C0` steers the pitch alone in a dive. A missile that misses can level out above the target height and fly away. The impact test (`0x006620F0`) misses it, and an out-of-bounds step leaves it alive in place. | A diving Dreadnought missile detonates when its flight levels out moving away from its destination. | None of the Ares, NPatch or Phobos rules in VERA fixes it independently. |
| A V3 or Dreadnought missile flies far away as its target takes off | `SpawnManagerClass::AI` passes the target object to the missile at launch (`0x006B75AC..0x006B75B6`). A Night Hawk can supply its distant waypoint. A departing jet can leave the missile without a destination, so it flies toward a retreat cell. | Each missile aims at the cell occupied at launch by an aircraft or a jumpjet with a destination. Buildings keep their footprint. | [Phobos](phobos-spawner-controls.md) uses the cell for all non-building targets by default (`MissileSpawnAttackCell=yes`, hook `0x006B75AC`). |
| Carrier aircraft pursue a target across the map | `SpawnManagerClass::AI` checks the launcher's range on starting a sortie (`0x006B7B43`), then keeps assigning the target to the wing (`0x006B76E3..0x006B7732`) even after it leaves range. | When a mobile target moves out of the parent weapon's range, the manager drops the target and recalls the aircraft. | VERA's own recall. |
| Paratroopers fly home when the drop zone is crowded | A soldier or vehicle in the landing cell blocks the drop. The plane tries only cells it crosses within `ParadropRadius=` of the target (four cells by default). After five unsuccessful passes, it flies away with the passengers still aboard. | After a pass with no drops, the plane searches up to 31 cells from its last aim point. It prefers connected ground and looks for a clear three-by-three area before trying a single cell. It still gives up after five consecutive passes without a drop. | VERA's own fix. |
| Prism Towers hit about 150 times too hard on some maps | `RulesClass::ReadGeneral` passes the modifier it has already multiplied by 100 to `ReadDouble` as the default (`0x0067114F`) and multiplies the result by 100 again (`0x0067116E`). A map or mode whose `[General]` lacks `PrismSupportModifier=` turns retail's 150 into 15000, so each supporting tower adds about 150 times the damage. Retail YR maps with such a `[General]`: Tour of Egypt, DryHeat, DryHeatmw, MountMoras, NearOreF and 13 campaign missions. | A `[General]` without the key keeps the value, as NPatch's fix (#2928). | NPatch plays its own fix. A game whose Rules are read the Ares way keeps Ares's fix (`1005D040`, hook `0x671152`), which divides by 100 before the read. |
| A harvester drives to a far refinery; a team recruits a far member | `ObjectClass::DistanceSquaredXY_To_Object @ 0x005F6500` and its coordinate twin `0x005F6560` square and add in 32 bits. Past about 181 cells on one axis or 128 on a diagonal the sum wraps negative, and the far object reads as the nearest (the dock scan `0x004DEE80`, team recruiting and a team's closest member). | The squares are taken in 64 bits and clamped to `0x7FFFFFFF`, as Ares does. | Ares plays the same fix (`1005C1A0`, hook `0x5F6515`; `1005C240`, hook `0x5F6560`). |
| Cancelling a burst skips the reload | `TechnoClass::Assign_Target` with no target (`0x006FCF5B`) resets the burst index, so stopping a Burst weapon mid-burst lets the next attack fire a fresh burst after only the short gap between shots. Stop does it, and so does Guard (G), whose Area Guard order clears the target first: a unit with a Burst weapon, such as an elite Grizzly, Rhino or Destroyer (`105mmE`, `120mmE`, `155mmE`, `Burst=2`), an Apocalypse (`120mmx`, `Burst=2`) or an IFV (`HoverMissile` `Burst=2`, elite 4), given G and Attack again between its shots fires every 3 to 5 frames (`TechnoClass::GetROF @ 0x006FCFA0`'s mid-burst `RandomRanged(3, 5)`) instead of waiting out `ROF=`. | A mid-burst index survives the cancellation, so the interrupted burst finishes and the full `ROF=` still separates bursts, as NPatch's fix (#2945). This also holds where the engine clears the target itself, as `DistributedFire=yes` does after each shot outside an Attack order (`0x006FF872..0x006FF8EB`), so an elite Aegis Cruiser (`MedusaE`, `Burst=2`) on Guard or moving keeps its bursts too. | NPatch plays the same fix. A game whose Rules are read the Ares way keeps every index (`1005D320`, hook `0x6FCF53`). |
| Selling a Construction Yard and undeploying it at once gives both | `EventClass::Execute` stores an ARCHIVE event's target on an object already selling (`0x004C6DAA` → `Set_ArchiveTarget @ 0x0070C610`), so the yard is both sold and turned back into an MCV. | An object already selling that has no archive keeps none. | Ares plays the same fix (`Networking_RespondToEvent_Selling`, `1005CE40`, hook `0x4C6DDB`). |
| An unfinished Prism Tower supports another | The supporter walk of `BuildingClass::Mission_Attack` (`0x0044B357..0x0044B4BD`) asks a tower's type, reload and mission but not its body state (`Building+534`), which the firing path asks, so a tower still under construction, or being sold, adds its support beam. | A tower in its construction or selling body supplies no support. | NPatch plays the same fix (#2978). |
| A Magnetron's beam follows its target at any distance | `WaveClass::Update_Wave @ 0x00762AF0` ends a wave whose target strays more than 2172 leptons, except a magnetic wave (type 3), so a Magnetron holds and drags a target however far it goes. | A magnetic wave decays once its target leaves the range of the owner's weapon 0 (the Magnetron's 12 cells). | NPatch plays the same fix (#2986). Ares ends the beam by `IsCloseEnough` (`WaveClass_Update_Beam`, hook `0x762B62`), which an Ares game keeps. |
| A frozen Construction Yard keeps building | An order already underway can keep progressing and spending credits while its only factory is frozen. | Production pauses if no other eligible factory is online. It resumes with the same progress when a factory returns. Orders paused by the player stay paused. | Ares already refreshes the queue on freeze and release. |
| A Chrono Legionnaire's erase pays veterancy twice, and pays for allies | `TemporalClass::Update` adds veterancy when the target is erased (`0x0071A917..0x0071A978`, no alliance test), and `TechnoClass::Record_The_Kill @ 0x00702D40` pays again (nothing for an ally). | Only Record_The_Kill's award is paid. | NPatch plays the same fix (#2942). A game whose Rules are read the Ares way keeps Ares's replacement of the block (`TemporalClass_Update_Erase`, `1004BBC0`, hook `0x71A917`). |
| A garrison kill pays the next occupant, not the shooter | FireAt advances a garrisoned building's fire index (`0x006FF031`) before the bullet kills, and Record_The_Kill's garrison branch (`0x00702F98`) pays the occupant at the advanced index. | The occupant who fired is paid. | NPatch plays the same fix (#2982). |
| A crashing Rocketeer or aircraft still fires and is fired at | GetFireError's check T19 (`0x006FC2D2`) asks only the falling flag, and the target checks have no crash check, so a Techno going down keeps firing and drawing fire until it lands. | A crashing Techno neither fires nor is a target. | NPatch plays the same fix (#2963). |
| Anti-air fire that downs a landing aircraft flies into its airbase | When a projectile's target expires, `BulletClass::PointerExpired` (`0x00468517`) hands it the cell under the target; a dying or docked aircraft is low, so the missile goes on to that cell on the pad. | A projectile loses its aircraft target when the aircraft dies, or when it expires on the ground with a home pad. | NPatch plays the same fix (#2951). |
| A ship stays paralysed for good after its Giant Squid dies with its owner | `FootClass::PointerExpired` (`0x004D998C..0x004D99A4`) drops a dead squid's link to the ship but leaves the ship's paralysis timer. | The timer ends with the link. | NPatch plays the same fix (#2959). |
| Stop does not make a Magnetron put down what it holds | The IDLE event clears radio contact, destination and target (`0x004C75F8`) but not the lift, and a wave that decays releases nothing, so the victim stays in the air with no beam. | Stop, and a wave that decays (a new target, the range above), let the victim go. | NPatch plays the same fix (#2962). With Phobos on, or with Fix Original Gameplay Bugs, a changed target alone lets go (hook `0x6FCF3E`); entering idle or assigning the same target keeps the hold, as the row below describes. |
| A vehicle a Magnetron lifts flies at Jumpjet speed with its own engine sounds | The lift copies the victim's Jumpjet block (`0x0054AD5C`), so it flies at `JumpjetSpeed=`, and `FootClass::AI @ 0x004DA530` plays its move sounds (drawing a random number at `0x004DAACB`) and, when dropped, its crash voice and sound (the drop's crash latch, `0x004DEBD3..0x004DEC5F`). | A lifted vehicle flies at its own `Speed=`, plays no move sound and, dropped, no crash voice or sound. | NPatch plays the same fix (#2956). |
| Radiation kills a dead soldier again | Foot radiation (`0x004DA554..0x004DA635`) has no health check, and `TechnoClass::ReceiveDamage` reports a soldier at 0 health dead again (`0x0070202E`), so one dying in radiation runs his death a second time. | Radiation skips a soldier already at 0 health. | NPatch plays the same fix (#2950). |
| A wave weapon in another slot draws and damages as the primary | A wave reads `GetFLH(0)` (`0x00762AF0`, `0x00762CA9`) and its sonic damage weapon 0 (`0x0075F395`); the radiation beam's anchor reads index 0 too (`0x006FD620`). Retail: the Magnetron's `MagneShake` (`TELE` Secondary) and the IFV's `Weapon10`/`Weapon11`. | Each follows the weapon that fired. | NPatch plays the same fix (#2944). Ares reads its own wave slot (hooks `0x762B62`, `0x75F38F`) and the firing index for the beam (`0x6FD64A`), which an Ares game keeps. |
| A warp still fires after the last Chronosphere is destroyed | Losing the last Chronosphere clears its grant and charge (`SuperClass::Deactivate @ 0x006CB7B0`). At the destination click, `HouseClass::Fire_SW @ 0x004FAE50` still copies the selected source cell (`0x004FAE7F..0x004FAE82`) and ClickFire admits the PostClick warp (`0x006CBA92..0x006CBA98`). | A deactivated Chronosphere refuses the destination click. A warp already launched finishes. | None of the three fixes this. NPatch #2936 covers a suspended Chronosphere. |
| A Chronosphere warp chosen beforehand still fires while the Chronosphere is held | With low power or no online provider the Chronosphere is suspended, which `SuperClass::CanFire @ 0x006CC360` refuses, but a warp already chosen goes through ClickFire's PostClick exemption (`0x006CB933..0x006CB95F`): `Fire_SW @ 0x004FAE50` launches it and only then restarts the Chronosphere's countdown (`0x004FAEA6..0x004FAEC1`). | A held Chronosphere refuses the warp click before anything happens. | NPatch plays the same fix (#2936). |
| A Construction Yard that cannot repack leaves an unreachable MCV, and its house can never lose | When the MCV of a repacking yard cannot be put down (`BuildingClass::Mission_Selling`, Put refused), the sale is refunded (`0x0044A16B..0x0044A176`), the yard disappears and the MCV stays in limbo, unreachable; its tracking count (`0x004FF700`) keeps ShortGame's base count (`0x004F8E92..0x004F8F77`) above zero, so the house is never defeated. | The MCV that cannot be put down is deleted with the yard, so the house can be defeated. The refund stays: it is the original's own fallback for a refused Put, and the yard is then simply sold. | NPatch plays the same fix (#2965). Ares instead forces the Put (`IKnowWhatImDoing`, `1005C5D0`, hook `0x449FF8`) and refunds nothing; that puts the MCV on a cell the original refuses (a tracked MCV on water), a rule change rather than the fix, so the switch leaves it to Ares games, which keep it. |
| A damaged MCV loses a point of health each time it deploys or undeploys | `UnitClass::Deploy` (`0x0073992B..0x00739953`) and the undeploy in `BuildingClass::Mission_Selling` (`0x00449E64..0x00449E74`, `0x0044A010..0x0044A039`) scale the health by the source's health over its type's `Strength=` times the new type's `Strength=`, under the chop control word, and truncate. Retail's MCVs and Construction Yards (`Strength=1000`) and the Slave Miner and its refinery (`2000`) share one Strength, yet nearly every damaged value loses a point: an MCV at 999 deploys into a yard at 998, which undeploys into an MCV at 997. | The new object keeps the same share of its `Strength=`, rounded to the nearest point and at least 1, so equal Strengths keep the health exactly. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| Slaves freed by a Lightning Storm, a Psychic Dominator or a falling vehicle go to a neutral house | The death of a Slave Miner hands its slaves to the attacking unit's owner, but passes 0 for the house (`0x0070205C`) even when the hit names one. A Lightning Storm's hit (`0x0053A5BD..0x0053A5D0`) names the storm's owner and no unit, so the slaves turn civilian. A Psychic Dominator's (`0x0053B150..0x0053B16B`) has no unit either and does not even name the Dominator's owner (see its kills below). A dropped vehicle removes the Slave Miner it crushes, or itself, without freeing the slaves for anyone (`0x0054CD6E`, `0x00746381`). | The slaves go to the house behind the hit when no unit is, for a Dominator its owner, whom the fix for its kills below names. For a dropped vehicle they go to the Magnetron's side, or, if no one is recorded for the drop, to the owner of the vehicle that crushed the miner. | None of them fixes it. |
| An aircraft shot down past the map's edge never lands and never goes away | The fall of a shot-down Fly aircraft (`0x004CD67F..0x004CD7A4` in `0x004CD600`, which `FlyLocomotionClass::Process` calls) drops it only over a cell `MapClass::In_Bounds @ 0x00568300` admits (`0x004CD748`). A combat aircraft may fly past the map's `Size=` edge on its way, and one shot down out there never reaches the ground: its impact, death weapon and removal (`0x004CD7AA..0x004CD8A8`) never run, and `AircraftClass::AI`'s map-leave removal (`0x00414F47..0x00414FD1`) spares a shot-down combat aircraft. The wreck stays its house's for the rest of the game, so it still counts toward the aircraft its airfields allow (`HouseClass::CheckBuildLimit @ 0x0050B370`, `0x0050B570..0x0050B5EB`): the house can build one aircraft fewer. | A wreck over a cell outside the map meets its impact at once and is removed, as with Phobos's fix, even one that would have drifted back over the map or that the map's edge would have removed quietly; over the map it falls as before. A shot-down Rocketeer needs no change: off the map its fall is slower but it still lands. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| A shipyard's rally point can be set on land, and the ships beach | `BuildingClass::SetRallyPoint @ 0x00443860` resolves the click in the Amphibious zone, so a land cell is accepted. | A naval factory's rally point takes only a water cell. | NPatch plays the same fix (#2953). |
| A War Factory still being built lets out a finished vehicle, which sticks in it | `BuildingClass::Exit_Object @ 0x00443C60` does not ask the build state, which `Factory_AI` asks only when production starts. | An unfinished War Factory holds its vehicle until it is built. | NPatch plays the same fix (#2954). |
| Ordering a garrison out with no free cell around kills it silently | The no-exit branch of the unload (`0x00458180`) calls `KillOccupants(NULL)`: the occupants vanish with no kill record. | The occupants stay inside. | NPatch plays the same fix (#2967). |
| A Magnetron lifts a tank out of a Tank Bunker | `TechnoClass::Assign_Target` turns an `IsLocomotor=` weapon's target in a Tank Bunker into the bunker (`0x006FCE4B..0x006FCEB5`), but the beam's detonation refuses only a vehicle still in its war factory (`BulletClass::DetonateAtCoord`, `0x0046953E..0x004695E6`). Installing a tank in a bunker does not turn away those already aiming at it, so a Magnetron that was aiming at the tank before it drove in lifts it out, and the tank keeps its bunker link. | The beam refuses a tank in a Tank Bunker as it refuses one in its war factory. A Magnetron still aiming at the tank keeps firing to no effect, as under Phobos's fix. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| An engineer's capture of a mind-controlled building leaves the controller's link | `TechnoClass::ChangeOwner @ 0x007017A0` clears only `+0x2E0`, so the old Yuri keeps the building on his control ring and in his control count. | The capture ends the mind control first. | NPatch plays the same fix (#2969). |
| Units keep attacking a building their house has just captured, and an ally can plant C4 on it | ChangeOwner resets only the captured building's own orders (`0x00448CEF`), so others keep it as their target, and a C4 charge is not refused on an ally's building. | A captured building is dropped as a target, and a demolition unit refuses an ally's building. | NPatch plays the same fix (#2973). |
| A unit force-firing a wall keeps shooting the ground after the wall is gone | Only `MapClass::DamageArea` drops a vanished wall as a target (`0x0070D4A0`), and only for the cells of its own spread whose wall is gone (`0x004896B2..0x004896BA`). `CellClass::DestroyOverlay` (`0x00480EF3..0x00480F03`) and the removal of an isolated damaged wall in `PostDestructionWallCleanup` (`0x004808A2..0x0048095F`) clear the wall without it. A wall that falls to its neighbour's destruction, to a crusher (`0x0073B056`) or to the Dolphin's sonic wave (`0x0075F46E`) therefore stays the target of whoever force-fires it, and they keep firing at the empty ground. | Every wall a blast, a crusher or a wave destroys is dropped as a target at once, as `DamageArea` drops its own cells. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| A unit chasing its target can lose it as it drives onto a high bridge | `FootClass::Approach_Target @ 0x004D5690` compares each cell it could fire from with the zone of the cell the unit is entering, but picks deck or ground by the unit's own OnBridge byte (`0x004D63D0`, and `0x004D669E` for the neighbouring cells). That byte is still false while the body is on the bank, so a search made there, as when the target has driven off, reads the zone of the ground under the deck. Every cell then fails and the unit drops its target. | The lookup asks whether the unit is moving onto the bridge, as the rest of the same function does (`0x004D6833`, `0x004D69A8`), so the unit keeps its target and crosses. `CloseRange=` units (the Brute) use a separate lookup with the same flaw (`0x004D6314`, `0x004D65F6`), which this fix leaves alone. | None of them fixes it. |
| An airfield on an attack loop reloads aircraft early and lets two share a pad | Connecting the airfield to a planning node (`0x00639800`) copies the loop. Each new order can break the first pad's radio link (`0x004C72F8`) while the aircraft stays there and restart Repair before its reload delay (`0x0044C937..0x0044C948`) expires. | An unarmed airfield cannot join an existing path. Its aircraft keep their pads and reload on schedule. | Ares gives each pad its own timer (`0x0044C844`, Ares `10014190`), preventing early reloads but leaving the pad conflict. Neither NPatch nor Phobos alone prevents either problem. |
| Stop leaves a passenger standing under a transport | Stop sends BREAK (`EventClass::RespondTo`, IDLE, `0x004C75E0`). A soldier or vehicle already in the transport's cell loses contact before it can board (`InfantryClass::Per_Cell_Process` at `0x0051A0D4`, `UnitClass::Per_Cell_Process` at `0x0073A5EA`) and stays in the cell with the transport. | Once the passenger shares the vehicle's cell and is still in contact, it finishes boarding despite Stop. Stop still works on the approach. | VERA's own fix. Ares, NPatch and Phobos in VERA leave this to the box. |
| Stop frees a landed aircraft's pad, and another aircraft lands on top of it | Stop (`EventClass::RespondTo`, IDLE) sends BREAK to every radio contact (`0x004C75E0`). An aircraft sleeping or guarding on its pad loses the pad but stays on it, and an aircraft waiting for a pad there takes it and lands on the same spot. | An aircraft on its pad keeps the pad through Stop; everything else Stop does is unchanged. | Phobos plays the same fix as part of its wider [Stop rework](phobos-stop-order.md). Neither Ares nor NPatch fixes it. |
| A built Psychic Sensor detects nothing, and removing it takes away detection it never added | `BuildingClass::AddSensorArrayAt @ 0x00455820` refuses the Construction mission the new building still holds, so nothing is stamped; removal re-reads the owner and radius and subtracts them anyway, so the count goes negative or wipes a captor's coverage. | The built sensor stamps its circles, and removal takes back exactly what was stamped. | NPatch plays the same fix (#2972). A game whose Rules are read the Ares way counts `SensorArray=` activations instead (`BuildingClass_SensorArrayActivate`, hook `0x455828`) and keeps that; its `DetectDisguise=` circle keeps the native path, so that half of the bug stays there. |
| Several Secret Labs repeat a technology, or grant nothing when they outnumber the technologies | `0x0068C112..0x0068C1B5` removes a drawn slot from a temporary list but indexes the original arrays by the drawn position, and returns early once the labs outnumber the choices. | Each lab draws evenly from the technologies not yet granted; when they run out, the list refills. | NPatch plays the same fix (#2933). |
| The Guard key puts an enemy's harvester in the selection on Area Guard | The harvester arm of the Guard key (`0x00730D60`) asks no ownership, and the event executor (`0x004C73B9`) asks none either, so a selected enemy harvester stalls on Area Guard. | The harvester arm asks that the player controls the harvester. | NPatch plays the same fix (#2955); Ares makes the same check (`GuardCommandClass_Execute`, `1005CAF0`, hook `0x730DB0`). |
| A Psychic Dominator's kills score for no one, or for the owner of a running Lightning Storm | The strike passes the Lightning Storm's house slot (`0x00A9FACC`), empty unless a storm runs, as the attacker's house. | The kills go to the Dominator's owner. | NPatch plays the same fix (#2938). |
| Dogs and Terror Drones can force-fire at water | GetFireError's T41 (`0x006FC7EB..0x006FC868`) refuses a water or beach cell only for `LandTargeting=`, not for `NavalTargeting=6` (dogs, Terror Drones). | A `NavalTargeting=6` unit refuses a water or beach cell. | NPatch plays the same fix (#2961). |
| Submarines and Dolphins can force-fire at trees on the shore | T41 reads the land under the target only for a cell; a tree is an object. | A `LandTargeting=1` unit refuses a tree standing on land. | NPatch plays the same fix (#2985). |
| A Terror Drone whose aircraft host is shot down drops to the ground below it | `ParasiteClass::CanPlaceAtVictim` refuses an airborne host (`0x0062AB52`), and `GetReleaseCoords` (`0x0062AC30`) puts the drone on the ground cell under the kill. | The drone is let go where the aircraft was, in the air, and crashes. | NPatch plays the same fix (#2957). |
| The Stop key calms a unit a Chaos Drone has turned berserk | Every click-issued order refuses a berserk unit (`0x006FFEC9`, `0x004D74E0`), but the Stop walk (`0x00730ECD..0x00730EE3`) does not. | The Stop key passes over a berserk unit. | Ares plays the same fix (`1005D110`, hook `0x730EE5`). |
| A building destroyed while it packs up for sale lets its crew out twice | `BuildingClass::Mission_Selling` lets the survivors out at the end of stage 1 (`0x0044A8A2..0x0044A8B5`) but leaves the building's NoSurvivor byte clear, so its death during the pack-up spawns them again. | Stage 1 marks the survivors out. | Ares plays the same fix (`1005C530`, hook `0x44A8A2`). |
| A Tank Bunker stays occupied after its tank is chronoshifted or removed | `UnitClass::Remove` keeps the unit's bunker link (`0x007440BD`). | A removed unit lets go of its bunker (`BuildingClass::ClearBunker @ 0x00459470`). | Ares plays the same fix (`1005D610`, hook `0x7440BD`). |
| A tank pulled out during Tank Bunker entry drives along cell corners | The bunker sends the tank to the centre of its foundation (`0x00459101..0x004591CE`). On a 2×2 bunker this is a cell corner. Drive adds each step to that position (`0x004B32AF`), so the tank can fire from farther away in some directions. | The first ordinary drive out of the bunker counts from the cell centre. | No matching fix is documented. [Phobos](phobos-tank-bunker-improvements.md) changes entry for odd-width bunkers. |
| A tank ordered to a Service Depot gets stuck inside its War Factory in RA2 mode | An Enter order can interrupt the exit and let the tank drive out sideways, keeping the factory's off-centre exit position (`game.exe 0x00706601..0x007066E4`, corresponding War Factory check in `gamemd.exe 0x00742D46..0x00742E41`). | The tank ignores depot orders while still inside and linked to the factory. It takes them again outside. | No matching fix is documented. [NPatch](npatch-fixes-buildings.md) holds vehicles in unfinished factories. |
| A Chrono Legionnaire who boards mid-warp leaves an invisible blocked cell | `InfantryClass::Remove` keeps his Teleport locomotor's Marked coordinate (`+0x28`, `0x0051DF27`), so the cell it marked stays occupied. | Limbo clears the Marked coordinate. | Ares plays the same fix (`1005CD50`, hook `0x51DF27`). |
| An amphibious unit chronoshifted onto water sinks | After a warp the sink-or-swim test (`0x00718871`) asks only `Naval=` (and Hover), not the MovementZone. | An Amphibious, AmphibiousCrusher, AmphibiousDestroyer or WaterBeach unit floats. | Ares plays the same fix (`1005D420`, hook `0x718871`). |
| A Terror Drone stays behind when its host is moved | `FootClass::SetLocation` (`0x004DB87E`) does not move the parasite eating the Foot. | The parasite takes the host's new Location. | Ares plays the same fix (`1005CA50`, hook `0x4DB87E`). |
| An assaulter clearing a garrison books the kills the wrong way round | `0x004586CA..0x004586D9` calls the assaulter's Record_The_Kill with the occupant as the killer: the assaulter is booked as lost to each occupant he kills, and the occupant's house scores and earns the experience. | Each occupant is booked as killed by the assaulter. | Ares plays the same fix (`1005C510`, hook `0x4586D6`). Ares's raid status (hook `0x4586CA`) stays Ares's own. No retail infantry is `Assaulter=`, so this matters for mods. |
| A computer player's damaged tank drives to a Naval Yard that refused it | A computer house's damaged vehicle looks for a repair station (`UnitClass::AI`, `0x0073671F`); `HouseClass::FindRepairBay` takes any nonzero answer to its CAN_LOAD query (`0x00455E4C`), not only ROGER, and a Naval Yard answers a land vehicle NEGATORY (`0x0043C3F3`). | Only a station that answers ROGER is taken. | Ares plays the same fix (`1005CB50`, hook `0x455E4C`) and also passes over a bay of the other Naval kind, aircraft pads and every bay for a `BalloonHover=` unit (a Kirov, a Floating Disc); that filter is a rule choice of Ares, which the switch leaves to Ares games. |
| A falling or warping-in vehicle can deploy | `TechnoClass::CanDeploySlashUnload` (`0x00700E47`) asks neither. | A falling or warping-in unit refuses to deploy. | Ares plays the same fix (`1005D1C0`, hook `0x700E47`). |
| A deployed soldier who undeploys stands idle for 450 frames | The undeploy arm of `InfantryClass::Mission_Unload` (`0x0051F716`) falls through to FootUnload's 450, where the function's other arms return 1. | The arm returns 1 after Guard. | Ares plays the same fix (`1005CD20`, hook `0x51F716`). |
| Gas and fire particle kills score for no one | Gas (`ParticleClass::Update_Gas`, `0x0062C2ED`) and fire (`0x0062CDE8`) particles damage with no attacker, so kills by a particle system a unit owns earn no veterancy and no score. Retail data has none: its gas clouds (the Virus's included) belong to the shared scenario systems, and no retail unit fires `UseFireParticles=`; this matters for mods. | They name their system's Techno owner as the attacker and its house as the source. | Ares plays the same fix (`1005CFE0`, hook `0x62C2ED`; `1005CFA0`, hook `0x62CDE8`). Ares's gas `DamageRange=` stays Ares's own. |
| A Service Depot repairs a vehicle that never reaches the pad | `BuildingClass::MissionRepairAndProduce` checks the distance on admission (`0x0044C7B4..0x0044C7BE`). If the first vehicle drives away during repairs, the next repair tick (`0x0044BD69..0x0044BD7A`) can heal a waiting vehicle and charge its owner while the vehicle is still far from the depot. | The depot checks the current vehicle's distance before starting or continuing repairs. A vehicle outside the repair radius keeps its order and must reach the pad first. | None of the three ports fixes it. |
| A Harrier or Black Eagle fires twice on one round, the "double shot" | `AircraftClass::Mission_Attack @ 0x00417FE0` charges a round only for state 4's release (`0x0041840E`), which the entry of state 1, 3 or 10 spends; an aircraft's own `DecreaseAmmo` (`0x0041B900`) does nothing. When state 4 refuses the shot because the target is just out of range (`0x00418544`), an aircraft that does not strafe goes to the follow-up state 5, left over from Red Alert. If the target came into range in the one frame between, state 5 fires (`0x004186B6`) without charging the round, and the aircraft keeps it and fires it on its next pass. Timed well, it repeats. Retail: the Harrier (`ORCA`) and the Black Eagle (`BEAG`) in YR and RA2 alike, and YR's MiGs of Boris's airstrike (`BPLN`). The strafing Hornet (`HORNET`) and Osprey (`ASW`) never reach state 5. | State 5's shot charges a round unless state 4's release already did, and the aircraft goes to state 1, whose entry spends it, as after a Fighter's shot from state 4: a Harrier with one round fires once and flies home. The shot, its Scatter and its random draw are unchanged; retail's `CurleyShuffle=yes` already sends the aircraft to state 1. An aircraft with unlimited ammo (`Ammo=-1`) has no round to charge and plays as the original. In a mod, a `Fighter=no` aircraft, whose round otherwise pays for a state-4 shot and its state-5 follow-up, also pays a round for a state-5 shot after a refused state 4, and with `CurleyShuffle=no` such a shot sends it to state 1 rather than back to state 4. | None fixes it. |
| A transport joining a miner's path can unload at the refinery | Planning Mode copies the miner's Enter order (`0x006367B0`). The refinery accepts the docking request without checking the vehicle again (`0x0043C7F6`) and queues Unload on the sender at the pad (`0x0043C788..0x0043C7B2`). | The refinery checks the vehicle's harvester or weeder type before reserving the pad. A transport keeps its passengers. | None of the three compatibility modes fixes it. Ares's `DockUnloadCell` changes the pad location. |
| A hovercraft given orders that keep reversing it slides into a wall and through it | `HoverLocomotionClass::Process` moves a hover unit along its own steering facing (`0x00514746..0x00514973`) and, when the step reaches another cell, only moves the unit's mark there; only the next cell of its path was asked whether it may be entered (`ProcessMovement @ 0x00514F70` → `UnitClass::Can_Enter_Cell @ 0x0073F0A0`). On a turn of more than 45 degrees `SpeedUpdate @ 0x00515ED0` asks for no speed and the unit brakes by `1 / (HoverBrake × 900)` a frame (1/27 on retail), so it coasts on its old facing for up to about 27 frames into cells nobody asked. Move orders alternating every few frames between two cells behind a wall keep it turning and coasting: an Amphibious Transport (`LCRF`) or an Amphibious APC (`SAPC`) slides into the wall cells, ends up stuck in one or comes out on the other side. Retail: every unit on the Hover locomotor: the Amphibious Transport and the Amphibious APC in YR and RA2, and in YR also the Robot Tank (`ROBO`) and Yuri's Hover Transport (`YHVR`). | Before a step that leaves the unit's cell for a cell other than its path's next one, the unit asks that cell as the original asks the next one. A cell refused outright (a closed gate, a wall or building it could only destroy, or no entry at all: impassable terrain, the map's edge, a tube crossing, or a crate for a computer player's unit), with no unit or infantry in it at the unit's height (ground or bridge deck), is not entered: the step ends at the edge of the unit's own cell, so it slides along the wall, and a unit pinned against it loses its speed. A unit pinned while its path's next cell is no longer beside it plans a new route from where it is. Cells that only other units block are entered as before, and the path's own steps, landing and putting out to water are unchanged. | None fixes it. |
| A hover harvester from a War Factory without a rally point parks at the exit and never mines (#6778) | A tracked harvester leaves on the factory's exit track with no destination. A hovering or walking (Mech) one goes to the exit cell, and the factory, which still holds its orders, keeps that destination when it arrives. The factory then lets go, but the harvester still has the cell it stands on as its destination, and a harvester with a destination does not look for ore. A rally point, or the next vehicle pushing it off the exit, frees it. Retail: no unit; it takes a mod's harvester on the Hover or Mech locomotor. | The harvester drops the destination it has reached when the factory lets it go, then looks for ore. | None fixes it. |
| A computer player's unit keeps switching between attackers that threaten it equally | A computer house's unit that is attacking an object and is hit by another asks the two threat scores (`TechnoClass::ShouldRetaliate`, `0x00708A81..0x00708AA8`) and refuses only an attacker that scores lower than its target. Of several equal attackers, such as the same tanks at the same health and distance, each hit turns it on the one that fired, so it keeps turning its turret and spends its shots on a new target, unlike the threat scan, which changes its pick only for a strictly greater score (`TechnoClass::Greatest_Threat @ 0x006F8DF0`). | An attacker that scores no higher than the target is refused, so the unit keeps its target; one that scores higher still draws it. | Phobos plays the same fix. NPatch's #2977 goes further: a computer house's object that holds a target does not retaliate at all, so under NPatch's fixes this comparison is never reached. Ares does not fix it. |
| A unit chronoshifted onto an Iron-Curtained unit leaves an invisible blocked cell where it stood | `TeleportLocomotionClass::Update_Position @ 0x00718260` kills a unit that warps onto an object it may not crush, such as one under the Iron Curtain (`0x0071840F`), and its tail then puts the dead unit's occupation mark down anyway (`0x0071872C..0x00718789`), on the cell it warped from. Nothing takes the mark off again, so that cell stays marked as occupied with no one in it. | The tail leaves the mark out for a unit that is dead, in Limbo or sinking. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| Once an infantryman has crossed a cell with a tree, other houses' infantry may not enter it | `InfantryClass::UnmarkCellOccupancy @ 0x00521850` resets a cell's infantry owner only once its sub-cells 2 to 4 are clear (`0x005218C8`), and a tree holds some of those sub-cells itself (a retail temperate tree, `TemperateOccupationBits=4`, sub-cell 4). So the house of the last infantryman to leave a tree's cell keeps it, and other houses' infantry are refused the cell for the rest of the game. | Each cell counts the infantry that marked it, and the last one to leave resets the owner; while one is still there it stays. The count is not saved: a load counts again the infantry standing on the map. As with Phobos's count, a Mark and a Clear that land on different cells or planes leave a count off by one, until the cell is empty again: one too high keeps the owner as the original does, one too low may reset it while an infantryman is still there. | Phobos plays the same fix. Neither Ares nor NPatch fixes it. |
| A Night Hawk or Siege Chopper that takes off outside the map cannot be targeted until it lands | A Techno's "in the map" byte (`TechnoClass+0x3D5`) is set by `TechnoClass::Unlimbo` from the cell it is put down in (`0x006F6CFE`); after that a factory's exit (`0x00443C81`) and `Per_Cell_Process` (`0x006F5139`) set it, and in flight Fly's latch (`0x004CD5F0`) sets it for an aircraft once it is over the map, and FootAI's BalloonHover admission (`0x004DA670`) for a unit that never lands. A Jumpjet that lands runs `Per_Cell_Process` only on touchdown, so one put down outside the map, as a reinforcement or a trigger's unit at the map's edge, flies in with the byte clear, and `TechnoClass::Evaluate_Candidate @ 0x006F7CA0` refuses it (`0x006F7DF1`): no defense or unit fires at it until it first lands. Retail: the Night Hawk (`SHAD`), in YR the Siege Chopper (`SCHP`), and the Hind Transport (`HIND`), which only maps place; the Kirov, Floating Disc, Rocketeer and Cosmonaut are BalloonHover and admitted. In VERA without the box, on XMP03T4, a Flak Cannon never fires at a Night Hawk that takes off on the high ground just outside the map and flies past it. | A Jumpjet in flight that moves into a cell inside the map sets the byte, as Fly's latch does for an aircraft, so it is targeted, and its sight counts, like any other object over the map. A BalloonHover Jumpjet is left to FootAI's admission. The other checks of the byte, such as whether a team has entered the map, follow it in the same way. | None fixes it. |
| A War Factory captured while it lets a vehicle out keeps the vehicle in its bay | `TechnoClass::ChangeOwner` queues Guard on the captured building (`0x00701524..0x0070156E`) even when it is a War Factory in Unload; the factory is ready at once, so Guard replaces Unload: a vehicle captured before the door opens never leaves the bay, and one already driving out leaves the door open behind it. | The captured factory keeps Unload, so the vehicle drives out for the new owner and the door closes. | None fixes it (#3593). |
| A Night Hawk destroyed on the ground kills its passengers, with no kill credit | `UnitClass::ReceiveDamage` stops every `Crashable=` transport's passenger escape (`0x00737FB0`) and leaves them to its Crash, which refuses a unit on the ground (`0x004DEBB6`); its UnInit then kills the cargo with no killer (`KillPassengers(NULL)`, `0x005F660D`). | A grounded `Crashable=` transport lets its passengers out like any other transport; an airborne one still crashes with them. | NPatch plays the same fix (NPExt changelog item 29, #2958). |
| A vehicle with two side-by-side barrels fires every single shot from the same barrel | With `Burst=1`, `TechnoClass::FireAt` stores the burst index's remainder (`idiv` at `0x006FF2C5`, stored at `0x006FF2CB`), which wraps to 0, so a Unit whose fire FLH has a side offset always fires from one side. | A Unit's `Burst=1` weapon with a non-zero side offset alternates sides; a unit firing from its centre line keeps it. | VERA's form of #2949: NPatch alternates every Unit's `Burst=1` shot, a single barrel's included. An explicit `[General] AlternateSingleBurstUnitSides=` in the rules or a map decides this one whatever the box says. |
| Buildings under Fog of War can lose part of their image or stay frozen after a Spy Satellite reveals the map | Fog stores a picture of each building. It can cut off the base of a tall building. A satellite reveals the map without thawing the picture, so an Engineer cannot enter the building until a unit approaches it. | A whole-map reveal thaws the buildings it exposes. When fog returns, it freezes the last known picture once the entire foundation is covered, even if only part was seen. The picture uses the visible building's depth mask position to keep the roof and base in view. | VERA fixes for #5909 and #5883. Only games with Fog of War freeze buildings. |
| An empty Tank Bunker pad loses the corner covered by a tied neighbour's shadow (#6392) | Ground buildings with equal `GetYSort` values stay in submission order. A shadow drawn first writes `z=-4`, so a neighbour's bib drawn later at `z=-3` fails the depth test and a piece of its pad disappears. | Ground objects with equal `GetYSort` values lie on the same screen row. They are ordered by render Y, which draws the right one first, so the shadow of the building to its left darkens the pad instead of cutting it off. A building's own animations still draw after it. | VERA's fix for #6392. |
| The front wall of an occupied Tank Bunker draws over the building beside it, such as a Psychic Tower's base (#6771) | The raised wall is an animation with `SpecialAnimYSort=750`, so it sorts 750 ahead of the bunker, while a 1x1 building next to the bunker sorts only 256 ahead. The neighbour draws first and the wall covers part of its base. An empty bunker has no wall. | While a vehicle is inside, the bunker, the vehicle and the walls all sort where the bunker stands and keep their own order among themselves: back wall, vehicle, front wall. A building in front of the bunker draws after all of them, and so does a vehicle standing at its left or right corner. Until the vehicle is installed, while the walls fall after it leaves, and for other buildings' animations, the original order stays. | VERA's fix for #6771. |
| A cliff covers a corner of a Construction Yard's pad (#6795) | Negative values in the building depth mask put the outer pad behind a neighbouring cliff. | With the fix enabled, an opaque 4×4 Construction Yard uses the base depth for recessed pixels where an adjacent cliff overlaps the pad, both in view and under fog. This extra draw leaves the depth buffer unchanged for units and animations. Art with a nonzero `NormalZAdjust=` or `ZShapePointMove=` keeps its own settings. | VERA's fix for #6795. |
| Defense turrets lack the marker behind buildings (#6431) | The Gattling Cannon, Sentry Gun, Flak Cannon, Patriot Missile System and Grand Cannon set `CanBeHidden=False` in ART. This skips the check for cover. | With See Hidden Objects on, these defenses get a marker when another building covers their centre cell. They keep the original setting if a mod changes their image, foundation or turret. | VERA's fix for #6431. |
| A deployed Desolator force-firing the ground stacks radiation without bound (#7085) | `BulletClass::DetonateAtCoord @ 0x004690B0` merges any site at the detonation centre (`RadSiteClass` merge `0x0065B534..0x0065B541`), keeping the old site's decayed level and adding the new `RadLevel` with no cap. `TechnoClass::Fire_At`'s `AreaFire=` branch rewrites the detonation to the cell under the firer, so repeated same-cell detonations less than `RadLevelMax` frames apart (a deployed Desolator force-firing, or trigger-delivered Nukes on one waypoint) add `RadLevel` minus the elapsed frames to the site's level and lifetime. The field's lifetime can outlast a match even though damage caps at `RadLevelMax=500`, but it still expires when its remaining time reaches zero. The deployed Desolator's Attack arm (`0x0051F330`) bypasses the Guard shim's `site->GetRadLevel() < weapon->RadLevel/3` gate. | With Fix Original Gameplay Bugs on, a stock merge adds at most the difference between `RadLevelMax` and what is left of the old field: repeated Desolator fire holds at 500 and expires once firing stops, and a faded field is still refreshed to full strength. Default stock play keeps the uncapped merge; a Phobos game already uses its own capped merge. | VERA's fix for #7085. No matching fix is documented for Ares or NPatch. |
| A ship held above water, or a hover craft on a bridge, still sinks when destroyed (`#7389`) | `UnitClass::ReceiveDamage` (`0x00737DE2..0x00737E32`) decides whether a dying vehicle sinks from its type, its weight and the land type under it, not from its height or bridge state. A ship held above water, such as a Destroyer lifted by a Magnetron, therefore runs the sinking hull state (`UnitClass::AI @ 0x007364A1..0x007365BB`): it stays alive at Health 1 and sinks from where it hangs, spawning wake animations at sea level. A Hover vehicle on a high bridge over water sinks the same way. | A ship held above water explodes instead of sinking, as does a Hover vehicle held by a Magnetron (`LocomotorTarget`); any other vehicle above the ground is destroyed outright. A dying vehicle on a bridge is destroyed outright too. Stock keeps the sinking hull. | Phobos plays the same fix (hook `0x737E2A`, `UnitClass_ReceiveDamage_Sinkable_BridgeOrHeight`, #1963). Ares and NPatch do not fix it. |
| A Hover craft a Magnetron lifts off a high bridge stays unselectable and undamageable | Lifting a target with an `IsLocomotor=` warhead (`FootClass::ImbueLocomotor @ 0x00710352`) leaves the target's `OnBridge` byte, its cell mark and, for a Unit, its unloading latch set. A Hover craft taken off the deck therefore stays on the bridge layer where the game no longer treats it as a ground target. | The lift clears a Unit target's unloading latch, and clears the target's cell mark and `OnBridge`; a Kratos-frozen wreck keeps its mark and bridge flag. Stock leaves them set. | Phobos plays the same fix (hook `0x710352`, #1781). Ares and NPatch do not fix it. |
| A vehicle being unloaded gets stuck after a Magnetron lifts it | The same `FootClass::ImbueLocomotor` lift leaves a Unit's unloading latch set, so the harvester or other vehicle cannot stop unloading or unload its cargo again while held and after it is dropped. | The lift clears the latch together with the state above. | Phobos plays the same fix (hook `0x710352`, #1781). Ares and NPatch do not fix it. |
| A `Crashable=` vehicle destroyed while a Magnetron holds it does not crash | `UnitClass::ReceiveDamage` (`0x00737D57`) starts the crash only when the victim is not held by a `LocomotorTarget`. A falling vehicle such as a Night Hawk's or a Siege Chopper's is removed straight away instead of spinning down, so its crash effects, damage and death do not play. | A held Unit whose type is `Crashable=` leaves the hold when the killing hit arrives and crashes as it would in the air. Stock keeps it held until it is removed. | Phobos plays the same fix (hook `0x737D57`, #1781). Ares and NPatch do not fix it. |
| A Magnetron's hold ends when its firer stops firing or enters idle | `UnitClass::EnterIdleMode` (`0x007389B1` region) releases the `LocomotorTarget`, and changing the firer's target does not, so a non-vehicle firer that stops firing enters idle and drops its victim, while one sent at another target leaves the victim hanging. | The firer's target alone decides: setting a different target, or none, releases the hold at once, while assigning the same target and entering idle keep it. Stock keeps the original releases. | Phobos plays the same fix (hook `0x6FCF3E` and jump to `0x7389C4`, #1781). Ares and NPatch do not fix it. |
| Weapon selection against a building or a tank in a Tank Bunker ignores a secondary `IsLocomotor=` warhead | `TechnoClass::WhatWeaponShouldIUse` (`0x006F3528`) asks a building target only about the primary warhead's `IsLocomotor=`: a unit whose secondary is a lift weapon and whose primary cannot hurt buildings still selects the secondary, while a unit whose primary is the lift weapon keeps it against a tank inside a Tank Bunker (the bunker link is not consulted either). | Against a building, or a target installed in a Tank Bunker, a primary `IsLocomotor=` warhead returns the secondary weapon and a secondary `IsLocomotor=` warhead returns the primary one. Stock keeps the original pick. | Phobos plays the same fix (hook `0x6F3528`, `Ext/Techno/Hooks.Firing.cpp`). Ares and NPatch do not fix it. |

No fix applies twice: a game with Ares, NPatch's fixes or Phobos already on plays that fix once,
in the form the table names.

## AI fixes

These fix code in the original computer AI that does not do what it plainly means to do. The
intent shows in the original itself: the code path it has, the value it reads or writes, or a
sibling case that works. A choice that only looks weak, such as never mending a bridge or aiming
a superweapon at a factory, stays as it is.

With the box enabled, these fixes apply to every computer, including map-defined houses.
[VERA AI](vera-ai.md#harvesters-from-its-war-factory) always uses the two harvester
fixes. The box extends them to Easy, Medium, Brutal and map-defined computer houses.
The enemy search follows the box for every computer. Human houses are
not affected. A save or replay recorded with the box on by an earlier build can go out of sync
once a computer plays one of these fixes; such recordings are not converted.

| Bug | Original | Fixed | The intent in the original |
| --- | --- | --- | --- |
| A computer's first harvester from its War Factory stops it building harvesters (#5742) | A new harvester scans for ore the frame it leaves the factory, while its radio contact 0 is still the factory. The factory arm of `UnitClass::Assign_Destination` (`WeaponsFactory=`, `0x00742D46`, RA2 `0x00706601`) only queues the ore cell it found for after the exit and sets no destination, so the harvest search counts a miss and writes the house's no-ore flag (`0x0073E911`, `House+0x242`; RA2 `+0x189`) with ore in reach. | The miss of a harvester still leaving its factory leaves the flag alone; once out, the harvester looks again, and a miss there still sets it. | The flag means the harvester found no ore. Here it found some, and the factory arm queues it for after the exit. |
| A computer never builds harvesters again once one has found no ore (#5746) | Nothing ever clears the no-ore flag, which the harvester branch of `AI_Choose_Unit` (`0x004FEB7B`) and the computer arm of `Mission_Guard` (`0x00740922`) read as "no ore in reach": after one miss the house chooses no harvester and leaves its idle ones parked for the rest of the match, after ore grows back or a new refinery stands by fresh ore. | Every 450 frames a house with the flag looks for ore within a harvester's long scan of each refinery and harvester, and clears the flag once ore it could reach lies there ([VERA AI](vera-ai.md#harvesters-from-its-war-factory)). | Both readers use the flag as "no ore in reach", not as "a harvester once missed". |
| Every computer starts against the first house in the list (YR) | A computer without an enemy measures each house's distance from its own base (`HouseClass::AI_Building_Strategy`, `0x004FD538..0x004FD71E`), but the three reads at `0x004FD63A`, `0x004FD649` and `0x004FD651` take the searching house's own base centre where they mean the candidate's. Every distance is zero, so the first house in the house list, usually a human, takes the anger point. | Those three reads take the candidate's centre, so the nearest house takes the point, the earlier on a tie. Equal anger and the computers banding together (`Computer_Paranoid`) stay as the original has them ([nearest enemy](ai-nearest-enemy.md)). | The search measures each distance (`0x004FD6A5..0x004FD6F1`) and keeps the least (`0x004FD6F6..0x004FD6FC`), and Red Alert 2's same search (game.exe `0x004E8990`) reads each candidate's centre. RA2 Mode plays that search, so this fix changes nothing there. |
| A computer whose search lands on an ally stays without an enemy | The same search counts allies (YR and RA2, game.exe `0x004E8990`). It runs only while the house has no enemy (`House+0x5600 == -1`) and gives the house it found one anger point; `HouseClass::UpdateAngerNodes` (`0x00504790`, game.exe `0x004EEBA0`) then picks the enemy and never picks an ally. A point on an ally leaves the house without an enemy, and the next search angers the same ally again, until some other house angers it. | The search passes the house's allies, so the nearest house that is no ally takes the point and becomes the enemy unless another house holds more anger. When every candidate is an ally, the original's choice stands: the first house in YR, the nearest in RA2 Mode (none with a computer on a lobby team, as before). | The variable the search exists to set is the house's enemy, and the rescan it feeds rules out allies; an ally's point never sets it. |
| A computer's own fire on its own base counts as an attack on it | `BuildingClass::ReceiveDamage @ 0x00442230` records an attack on the owner's base, its frame and the attacker's house (`House+0x54D8`, `+0x54DC`, written at `0x0044229C` and `0x004422B4`), for any attacker, then calls `RespondToBaseAttack @ 0x00708080`. So a house's own splash, or an ally's, on its own building puts its AI in the base-attacked state, holds back its base rebuilds for `AIRestrictReplaceTime=`, and meets an Ares AI superweapon's attacked condition. | A hit by the house itself or by a house it counts an ally records nothing and calls nothing. An enemy's hit, even one that deals no damage, records as before. | RespondToBaseAttack, the call the record is written for, refuses such an attacker as its first gate (`0x007080DF..0x007080ED`, `HouseClass::IsAlliedWith`): friendly fire is not meant to be an attack on the base. |
| A Soviet computer never builds a Nuclear Reactor | A computer short of power puts a power plant before its next building (`AI_Choose_Building`, `0x004FE6F6..0x004FE943`). A house of a side other than 0 and 2 takes `NodAdvancedPower=` when the prerequisite helper `0x00505360` admits it, else `NodRegularPower=`. The list it hands the helper holds the house's buildings themselves (`House+0x6C`, copied at `0x004FE7A7..0x004FE828`), where the helper compares building types, so no prerequisite ever matches: the advanced plant passes only when it has none. The retail Nuclear Reactor needs a Battle Lab and a Construction Yard, so every Soviet computer builds Tesla Reactors only. RA2 Mode has the same list (game.exe `0x004E99E4..0x004E9A79`, helper `0x004EF740`), and there a side 2 house takes the same branch. | The helper gets the types of the house's buildings, so a computer that owns every prerequisite of the advanced plant and can legally build it (tech level, owner and build limits) plans it instead of falling back to `NodRegularPower=`. A game whose Rules are read the Ares way is unchanged: Ares replaces this choice with one that already reads the house's buildings. | The helper's own loop compares each entry with a building type (`0x005053B2`) or with the types of an `[AI]` list (`POWER`, `TECH` and the rest, `0x00505443`), and its other callers (`AI_RecalcBuildOptions @ 0x005054B0` and the base-defense candidate builders) hand it building types. |

The enemy search fix changes how a match feels. Human players come first in the house list, so
with the original's search a computer usually starts with a human as its enemy. With the fix each
computer starts against the house whose base is nearest its own, so in a free-for-all the
computers also fight each other from the start. In a team game a computer whose nearest house is
a teammate takes the nearest opponent instead. `[General] AINearestEnemy=yes` goes further, as its
page says, and its own search decides where it is on.

## Rules data fixes

The same values stand in YR's `rulesmd.ini` and RA2's `rules.ini`; both are corrected the same way.

| Section | Key | Retail | Fixed | Evidence |
| --- | --- | --- | --- | --- |
| `[FlakGuyAAGunE]` (elite Flak Trooper, anti-air) | `Damage` | 8 (rulesmd.ini 24744, rules.ini 17724) | 16 | With `Burst=2` an elite trooper does less anti-air damage than a veteran (table below), although veterancy only ever makes a unit stronger. Retail's 8 looks like 16 with its × 2 left out (a guess: nothing in the data says so). |
| `[FlakTrackAAGunE]` (elite Flak Track, anti-air) | `Range` | 8 (24713, 17693) | 10 | A rookie's `[FlakTrackAAGun]` reaches 10, so an elite Flak Track's anti-air gun reached 2 cells less than a rookie's. |
| `[FlakWeaponE]` (elite Sea Scorpion, anti-air) | `Range` | 10 (24702, 17682) | 12 | A rookie Sea Scorpion's `[FlakWeapon]` reaches 12, so an elite one's anti-air gun reached 2 cells less than a rookie's, the Flak Track's slip. Its comment says it belongs to the Flak Cannon, but only the Sea Scorpion fires it (`[HYD] EliteSecondary=`, rulesmd.ini 7997, rules.ini 5652): the Flak Cannon (`[NAFLAK]`) names no elite weapon and, as a building without `Trainable=yes`, never gains veterancy. |
| `[SquidPunchE]` (elite Giant Squid) | `Projectile` | `InvisibleAll` (25275, 18121) | `InvisibleLow` | `[SquidPunch]` says why it was changed for the rookie: `Projectile=InvisibleLow ;gs ! Dude! This gives the squid an anti-air weapon! --> was InvisibleAll`. The elite copy was missed, so a veteran squid chased aircraft. |

The Flak values are slips, not balance: in each, a weapon's elite form is weaker than the
rookie or veteran form of the same weapon, which veterancy never means (those forms are the
sibling cases that work). The ranges take the rookie's value. For the elite Flak Trooper's
Damage, retail's 8 looks like 16 with its × 2 left out (a guess: nothing in the data says so);
at 16 the elite trooper does somewhat more than a veteran in play, with the delays below counted.
Each keeps `Burst=2` and its other values; the elite Flak Track keeps Damage 20. No Westwood
comment or patch note gives a reason: RA2 and YR carry the same numbers.

Nominal anti-air damage per frame before the target's armour, `Damage × Burst × firepower / (ROF
× ROF multiplier)` with `VeteranCombat=1.1` and `VeteranROF=0.6`. The Flak Trooper's veterancy
brings `FIREPOWER` and `ROF`; the Flak Track's brings `FIREPOWER` and, only when elite, `ROF`:

| Unit | Rookie | Veteran | Elite, retail | Elite, fixed |
| --- | --- | --- | --- | --- |
| Flak Trooper (`FLAKT`) | 0.80, range 8 | 1.47, range 8 | 1.17, range 8 | 2.35, range 8 |
| Flak Track (`HTK`) | 1.40, range 10 | 1.54, range 10 | 2.93, range 8 | 2.93, range 10 |

The nominal figures leave out two delays the game adds: the 3 to 5 frames between a burst's two
shots (`TechnoClass::GetROF @ 0x006FCFA0`'s mid-burst `RandomRanged(3, 5)`) and the 0 to 2
random frames added to `ROF=` before the veterancy multiplier. They also leave out that the
veterancy firepower bonus rounds down to whole damage (8.8 to 8, 17.6 to 17). With all three the
Flak Trooper plays about 0.77, 1.43, 0.83 and 1.76 and the Flak Track 1.35, 1.46, 2.28 and
2.28, so a fixed elite Flak Trooper fires nearly a quarter more anti-air damage than a veteran one.

Other retail elite anti-air weapons also hit less hard per shot than their rookie forms. Their
intent is unclear, and they stay as they are: in YR, the Gattling Tank's (`YTNK`) second and third
anti-air stages (`[AAGattling2E]` Damage 25 against `[AAGattling2]`'s 30, `[AAGattling3E]` 25
against `[AAGattling3]`'s 40).

## Known and left as they are

- `[MGTK]` has `EliteSecondary=MirageGunE` but no `ElitePrimary=` (its weapon moved from
  `Secondary=` to `Primary=`), so a veteran Mirage Tank keeps firing `MirageGun`. Not fixed on
  purpose: an elite Mirage Tank is strong enough already.
- The Gattling Cannon (`[YAGGUN]`) fires its own anti-air stages, `[AAGattCann]`,
  `[AAGattCann2]` and `[AAGattCann3]` (Damage 30 and Range 12 at every stage, ROF 16, 8 and 4),
  but its `EliteWeapon2=`, `EliteWeapon4=` and `EliteWeapon6=` name the Gattling Tank's elite
  set, `[AAGattlingE]`, `[AAGattling2E]` and `[AAGattling3E]` (Damage 25, Range 8), so an elite
  Gattling Cannon would reach 4 cells less far and hit 5 less hard. Left as it is: in retail the
  Gattling Cannon never gains veterancy (`Trainable=` defaults to no for buildings, and `[YAGGUN]`
  does not set it), so this matters only when a mod makes it trainable (`Trainable=yes`).
- A War Miner that finds no ore parks on Guard and does not go back to work when ore grows
  again; only the Chrono Miner of a human player returns from Guard by itself (beside its own
  refinery). Mission_Harvest's scan miss (`0x0073E8EA..0x0073E91C`) leads to state 4, which queues
  Guard (`0x0073EEA6..0x0073EF71`), and `UnitClass::Mission_Guard @ 0x00740810` brings a human
  house's miner back only for `Teleporter=yes` (`0x00740943`). A computer house's miners stay
  parked once any of its miners has missed: the miss sets `House+0x242` (`0x0073E911`), which no
  code clears and Mission_Guard's computer arm asks (`0x00740922`). Phobos changes both (miners
  keep looking for ore instead of going to Guard); that is a new behaviour, not a correction of a
  slip, so Fix Original Gameplay Bugs leaves it. The computer half belongs to the computer
  players' AI, not to this switch.
- `[ASWLauncher] Range=-2 ; infinite` is intended, as its comment says.
- A vehicle a Magnetron drops onto infantry clears the whole cell (`CellClass::RemoveContent`,
  `0x0047EAF7`). Phobos withdrew its own fix for this, which left invisible blocked cells in
  multiplayer games, so the intended clean-up is unclear; Fix Original Gameplay Bugs leaves it.
- A vehicle's own Drive, Ship, Jumpjet or Teleport locomotor is not powered on again when a
  Magnetron's lift ends (`0x004AF94D`, `0x0054DADC`, `0x0069F05D`, `0x00719F17`). Only a
  deactivated unit has its locomotor off, and in retail data that is only the Robot Tank, which
  is Hover (an Ares game's EMP can deactivate others); Fix Original Gameplay Bugs leaves it.
  With Phobos on, a unit that lands from a lift has its locomotor on when it is active and off
  when it is deactivated or under EMP.
- An entry bug from the same list is not reproduced in VERA either, so it is left until it is: a
  Bio Reactor said to take more infantry than its five seats, as an arriving infantryman is let
  into a building without CAN_LOAD (`0x0051A298`; with one seat free, one of three Initiates sent
  gets in).
- The first vehicle ordered into an Amphibious Transport afloat gives up as the transport sets out
  to fetch it: `FootClass::Mission_Enter` takes the transport's DOCKING answer as a refusal
  (`0x004D92CE`). Five soldiers on the bank all board one on a river. With Phobos on, the vehicle
  waits (hook `0x4D92BF`); Fix Original Gameplay Bugs leaves it.
- Selling a vehicle that stands on a wall through the sell cursor (`0x00692AD6`, `0x004C6F55`)
  does not happen in VERA: its wall-selling cursor refuses a cell with an object on it, and a
  unit is sold only in an Ares game, at a building that takes it. There is nothing to fix.
- An infantryman who finds a transport full as he takes his last step may leave an occupation
  mark behind: he scatters (`0x0051A488..0x0051A4B5`), and Scatter runs his locomotor again at
  once (`0x0051D45B..0x0051D478`), inside the arrival that then ends the new walk
  (`0x0075BE98..0x0075BF38`). He stays in the transport's cell, and the cell he was sent to stays
  marked. With Phobos on, VERA skips that run for a refused man (hook `0x51D45B`), and he walks
  away on his next frame; Fix Original Gameplay Bugs leaves it.
- Phobos also skips a Teleport's final mark for a unit on its way into a transport (hook
  `0x7196BB`) and, together with it, refuses boarding on a bridge (hooks `0x73769E`, `0x70D842`,
  `0x70D910`). That is a change of design, not a repair, and the leak it guards against has not
  been reproduced in VERA; the part with clear evidence, a Chrono Legionnaire who boards mid-warp,
  is fixed above. The switch leaves the rest.
- A mind-controlled Slave Miner that deploys becomes its controller's for good, as the refinery
  it becomes has no mind control to keep. A mind-controlled MCV cannot deploy at all
  (`UnitClass::CanDeploy`, `0x00700ED0`), and a Psychic Dominator's control is permanent anyway.
  Keeping the control would need mind-controlled buildings, a new feature (Phobos adds them), so
  Fix Original Gameplay Bugs leaves it.
- The veterancy rate bonus (`ROF` in `VeteranAbilities=`) does not reach a sonic weapon, such as
  the Dolphin's, or a weapon with a live spark, fire or railgun particle system:
  `TechnoClass::GetROF @ 0x006FCFA0` returns early for them (`0x006FCFE0..0x006FD036`). NPatch
  fixes it (#2946); Fix Original Gameplay Bugs leaves it on purpose, as it would raise these
  veteran units' rate of fire.
- A unit on Area Guard looks for a new target later after a kill than on other missions.
  Phobos restarts its mission timer when its target dies (hook `0x707A2E`); that tunes how
  quickly the mission comes round again rather than correcting a slip, so Fix Original
  Gameplay Bugs leaves it.
- A Jumpjet unit (the Rocketeer, the Cosmonaut, the Floating Disc) stays on its Move mission
  after it arrives: `FootClass::Mission_Move` (`0x004D4203`) ends the move only once the
  destination is cleared, and a hovering Jumpjet keeps it. It still fires at enemies in range
  and holds over the ordered cell, so whether Westwood meant the move to end there is unclear;
  Phobos ends it within a cell of the destination (hooks `0x4D4203`, `0x4D4221`). Fix Original
  Gameplay Bugs leaves it. Phobos's Rocketeer fix for a target out of range (hook `0x51AB5C`)
  has nothing to fix in VERA: a Rocketeer sent at a far target stops within range and fires.
- Stop's other quirks stay: it does not end Area Guard or an attack-move, a stopped aircraft
  may pause in the air before it flies home, and a unit under an elevated bridge does not stop.
  With Phobos on its [Stop rework](phobos-stop-order.md) (hook `0x4C75DA`) changes these, the
  last only for the unit's target; they are choices about what Stop should do, not slips. Fix
  Original Gameplay Bugs keeps only its pad fix, and that covers an aircraft already on its pad:
  without Phobos one still coming down onto it gives the pad up to Stop, as the stop sends it to
  a cell near where it is and that order releases the pad
  (`0x0041ACC0..0x0041ADA6`). It asks for the pad again at once and lands as before.
- A sonic wave damages a wall whatever its warhead says: `WaveClass::DamageArea` (`0x0075F330`)
  damages a wall at `0x0075F46E` without asking `Wall=`, unlike every other damage path, and
  retail `SonicWarhead` has no `Wall=yes`. In retail only the Dolphin (`DLPH`,
  `SonicZap`/`SonicZapE`) fires a sonic wave, and that wave damages everything along its path,
  allies included. Breaking walls fits that; Westwood's intent is unclear, and players know the
  wave this way. Ares fixes it (`1005D7A0`, hook `0x75F46E`), and an Ares game keeps that fix; Fix
  Original Gameplay Bugs leaves it.
- Engine bugs players report but no one has reproduced in VERA stay out until they are.
