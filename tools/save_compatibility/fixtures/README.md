# Historical player-save fixtures

These authored worlds contain VERA state and a small hand-written ruleset. They
can be redistributed and loaded without the original player's files. Each
fixture comes from the `GameSnapshot::save_validated_with_presentation` writer
at the revision listed below. The input includes a saved rules record, terrain with live
cell land, a local view and a registered player House. The historical writer
loads its own file through `load_with_resources` and `restore_player_world`
and executes the saved command before it accepts the fixture.

| File | Writer commit | Generator mode |
| --- | --- | --- |
| `v0.3.8.sav` | `9edbfe483` | `skirmish` |
| `v0.3.9.sav` | `e553406e4` | `campaign` |
| `v0.3.9-tunnel.sav` | `e553406e4` | `tunnel` |
| `v0.4.0.sav` | `fee2773ca` | `skirmish` |
| `v0.4.0-alpha.sav` | `fee2773ca` | `alpha` |
| `v0.4.0-sequence.sav` | `fee2773ca` | `sequence` |
| `main-eb05f451e.sav` | `eb05f451e` (pre-release) | `skirmish` |
| `main-eb05f451e-images.sav` | `eb05f451e` (pre-release) | `image-states` |
| `main-41f140f93.sav` | `41f140f93` (pre-release) | `skirmish` |
| `main-6d6caa108.sav` | `6d6caa108` (pre-release) | `skirmish` |
| `main-ffe8b25af.sav` | `ffe8b25af` (pre-release) | `skirmish` |
| `main-93ab2ce86.sav` | `93ab2ce86` (pre-release) | `skirmish` |
| `main-06789b62b.sav` | `06789b62b` (pre-release) | `skirmish` |
| `main-8d55b4a73.sav` | `8d55b4a73` (pre-release) | `skirmish` |
| `main-8852f7a76.sav` | `8852f7a76` (pre-release) | `skirmish` |
| `main-bc55c35e7.sav` | `bc55c35e7` (pre-release) | `skirmish` |
| `main-30e9a0f38.sav` | `30e9a0f38` (pre-release) | `skirmish` |
| `main-a33fcac81.sav` | `a33fcac81` (Wasm extension modules) | `skirmish` |
| `main-d17e45e42.sav` | `d17e45e42` (Wasm module control points) | `skirmish` |
| `main-2e39b88dd.sav` | `2e39b88dd` (Wasm modules and ArtImageSwap) | `skirmish` |
| `main-2e67ebaa8.sav` | `2e67ebaa8` (pre-release merge) | `skirmish` |
| `main-fb29ff473.sav` | `fb29ff473` (Wasm modules, ArtImageSwap and NPatch) | `skirmish` |
| `main-b268ba798.sav` | `b268ba798` (Wasm module control points, ArtImageSwap and NPatch) | `skirmish` |
| `main-0b918d053.sav` | `0b918d053` (Wasm client modules on the control points) | `skirmish` |
| `main-c3609b58a.sav` | `c3609b58a` (per-house driver policy, PR #4576) | `skirmish` |
| `main-a17a144ca.sav` | `a17a144ca` (shared Chronosphere and Temporal warp-out flag) | `temporal` |
| `npatch-1ec2905bba.sav` | `1ec2905bba` (NPatch launch setting and NPExt fixes) | `skirmish` |
| `v0.4.3.sav` | `f0e5a0ebb` | `skirmish` |
| `main-91a672bbb.sav` | `91a672bbb` (Wasm module house production, PR #5410; unit sensor cells, PR #4890) | `skirmish` |
| `main-3d1927ff9.sav` | `3d1927ff9` (No Harvester Auto-Attack) | `skirmish` |
| `sparse-349f00aba.sav` | `349f00aba` (sparse building facts) | `skirmish` |
| `main-384dc4046.sav` | `384dc4046` (one map owner) | `skirmish` |
| `storms-272bc4f52.sav` | `272bc4f52` (concurrent Lightning Storms, PR #5388) | `skirmish` |
| `vera-ai-96902ab33.sav` | `96902ab33` (VERA AI) | `skirmish` |
| `vera-commander-7c6657113.sav` | `7c6657113` (Brutal VERA commander) | `skirmish` |
| `ra2-drop-640d23603.sav` | `640d23603` (RA2 deployment sound) | `skirmish` |
| `ra2-drop-164fa3ba3.sav` | `164fa3ba3` (commander and RA2 deployment sound) | `skirmish` |
| `main-a37147b3f.sav` | `a37147b3f` (extension switches, PR #5524) | `skirmish` |
| `brutal-queues-e54fc3786.sav` | `e54fc3786` (Brutal VERA player queues) | `commander` |
| `brutal-queues-a4464d4c8.sav` | `a4464d4c8` (player queues and NPatch side rules) | `commander` |
| `ra2-ai-7f10b24a6.sav` | `7f10b24a6` (RA2 Mode base defense values) | `skirmish` |
| `derelicts-d544daedb.sav` | `d544daedb` (derelict building power latch) | `skirmish` |
| `main-manager-stores.sav` | `b27dea44e8` (manager stores in the snapshot envelope and the Bomb cache removed) | `skirmish` |
| `derelict-manager-stores.sav` | `f62cad1ae` (derelict power and manager stores) | `skirmish` |
| `ra2-ai-4a3b3ab31.sav` | `4a3b3ab31` (RA2 Mode base defense values, derelict power and manager stores) | `skirmish` |
| `main-4ffbf189b5.sav` | `4ffbf189b5` (Phobos airstrike marker owner, PR #5688) | `skirmish` |
| `main-a91ae1cbb3.sav` | `a91ae1cbb3` (Phobos AlternateFLH weapon offsets, PR #5731) | `skirmish` |
| `main-9b32d6cbd2.sav` | `9b32d6cbd2` (Phobos custom radiation types, PR #5764) | `skirmish` |
| `main-f5624a8ba.sav` | `f5624a8bac` (Phobos AutoDeath and PassengerDeletion, PR #5835) | `skirmish` |
| `main-2fa56e65b.sav` | `2fa56e65b` (Phobos Mission.Move team scripts, PR #5813) | `skirmish` |
| `main-ccccbcf1d.sav` | `ccccbcf1d3` (Upgrade Crate Limit, PR #5876) | `skirmish` |
| `main-26715e34e.sav` | `26715e34ea` (Extra Upgrade Crates, PR #5884) | `skirmish` |
| `main-5c39b4800.sav` | `5c39b4800` (Phobos AttachEffect runtime switch) | `skirmish` |
| `bot-seats-05756bb86.sav` | `05756bb86` (Wasm bot seats, RFC 0001 6j) | `skirmish` |
| `phobos-shields-c6e403ccd.sav` | `c6e403ccd` (Phobos shields, PR #5984) | `skirmish` |
| `phobos-ore-spawners-0e5acfe8e.sav` | `0e5acfe8e` (Phobos ore spawners, PR #6010) | `skirmish` |
| `phobos-pip-scale-b6e9c163d.sav` | `b6e9c163db` (Phobos PipScale and Weeder pips, PR #6023) | `skirmish` |
| `main-2eb13ccd5f.sav` | `2eb13ccd5f` (Phobos custom insignia on the PipScale writer, PR #6022) | `skirmish` |
| `phobos-jumpjet-climb.sav` | `04032b47a2` (Phobos Jumpjet climb, OmniFire, PipScale and insignia) | `skirmish` |
| `per-factory-5b310138a.sav` | `5b310138a` (experimental per-factory production queues) | `skirmish` |
| `phobos-falling-damage-868d0ea91.sav` | `868d0ea91` (Phobos custom falling damage, PR #6031) | `skirmish` |
| `phobos-ore-gathering-b60ed8ef4.sav` | `b60ed8ef4` (Phobos custom harvester gather animations, PR #6054) | `skirmish` |
| `phobos-alternate-flh-ports-5cf991de3.sav` | `5cf991de3` (Phobos AlternateFLHs list, PR #6074) | `skirmish` |
| `phobos-crate-improvements-b4bac9ef9.sav` | `b4bac9ef9` (Phobos crate improvements without `HealBaseNoScatter`) | `skirmish` |
| `phobos-heal-base-no-scatter.sav` | `524eb5206f` (Phobos crate improvements with `HealBaseNoScatter`) | `skirmish` |
| `phobos-alternate-flh-and-heal-base.sav` | merged writer (Phobos AlternateFLHs and `HealBaseNoScatter`) | `skirmish` |
| `phobos-missing-cameo.sav` | `601c371f9b` (Phobos `MissingCameo` runtime switch) | `skirmish` |
| `phobos-veinhole-weeds.sav` | `abb143b0ea` (Phobos veinhole monsters, weeder harvesting and weeds) | `skirmish` |
| `phobos-team-considered-as.sav` | `68abc655db` (Phobos considered-as team members, PR #6115) | `skirmish` |
| `phobos-timer-blink-color.sav` | `88e5cda1c8` (Phobos `TimerBlinkColorScheme` runtime switch) | `skirmish` |
| `v0.4.9-units.sav` | `f46268e28` | `units` |
| `phobos-keep-target-on-move.sav` | `a169875fd6` (Phobos `[VehicleType] KeepTargetOnMove`) | `skirmish` |
| `phobos-prone-speed-land-only.sav` | `cf04c93238` (Phobos prone speed and land-only secondary-fire sequences, PR #6157) | `skirmish` |
| `phobos-destroy-anim.sav` | `8f313e2d82` (main after PR #6171; Phobos `DestroyAnim.Random` from PR #6167) | `skirmish` |
| `phobos-prone-speed-and-keep-target.sav` | `433b2604b0` (merged prone speed, `DestroyAnim.Random` and `KeepTargetOnMove`) | `skirmish` |
| `phobos-deploy-direction.sav` | `6a94808c22` (Phobos vehicle deploy direction and animations, PR #6162) | `skirmish` |
| `astar-corridor.sav` | `07d5f2ed83` (vehicle approach and arrival orders) | `skirmish` |
| `move-together.sav` | `15140f9f7f` (Move Together orders) | `skirmish` |
| `m2-epoch3-skirmish.sav` | First Milestone 2 epoch-3 save (live `APC` and `POST`) | `skirmish` |
| `m2-epoch3-corridor.sav` | `f50478403a` (Milestone 2 with corridor orders, before group pacing) | `skirmish` |
| `adaptive-commander.sav` | `529628ff6f` (selectable VERA AI) | `skirmish` |
| `ai-building-queue.sav` | `c7645db23c` (AI building queue and runtime structure queue gates) | `skirmish` |
| `classified-cameos.sav` | `c6f9726e24` (sidebar and factory orders retain their production class) | `skirmish` |
| `phobos-grinder-extras.sav` | converted from `classified-cameos` | `skirmish` |
| `phobos-terrain-animation.sav` | converted from `phobos-grinder-extras` | `skirmish` |
| `phobos-chrono-teleport.sav` | `7d6bb2ed23` (Phobos chrono teleport delays and warp animations, PR #6371) | `skirmish` |
| `module-plan-orders.sav` | converted from `phobos-chrono-teleport` | `skirmish` |
| `phobos-terrain-objects.sav` | converted from `module-plan-orders` | `skirmish` |
| `phobos-factory-restrictions.sav` | `93039dfdf0` (Phobos factory restrictions, PR #6299) | `skirmish` |
| `wide-overlay-ids.sav` | converted from `phobos-factory-restrictions` | `skirmish` |
| `module-attach-routines.sav` | converted from `wide-overlay-ids` | `skirmish` |
| `phobos-terrain-radar-color.sav` | converted from `module-attach-routines` | `skirmish` |
| `vera-team-command.sav` | converted from `phobos-terrain-radar-color` | `skirmish` |
| `phobos-drop-pod.sav` | converted from `vera-team-command` | `skirmish` |
| `phobos-weapon-firing.sav` | converted from `phobos-drop-pod` | `skirmish` |
| `phobos-firing-anim.sav` | `phobos-weapon-firing` (converted) | `skirmish` |
| `phobos-warhead-anim.sav` | `phobos-firing-anim` (converted) | `skirmish` |
| `kratos-anim-damage.sav` | `phobos-warhead-anim` (converted) | `skirmish` |
| `phobos-parasite-grapple.sav` | `kratos-anim-damage` (converted) | `skirmish` |
| `phobos-jumpjet-overrides.sav` | `phobos-parasite-grapple` (converted) | `skirmish` |
| `phobos-mind-control-threat-delay.sav` | `phobos-jumpjet-overrides` (converted) | `skirmish` |
| `phobos-anim-weapon-attach.sav` | `phobos-mind-control-threat-delay` (converted) | `skirmish` |
| `phobos-anim-crater-detached-report.sav` | `phobos-mind-control-threat-delay` (converted) | `skirmish` |
| `phobos-anim-weapon-attach-and-crater-detached.sav` | `phobos-anim-weapon-attach` (converted) | `skirmish` |
| `phobos-shield-transfer-state.sav` | `phobos-anim-weapon-attach-and-crater-detached` (converted) | `skirmish` |
| `kratos-aircraft-pitch.sav` | `phobos-shield-transfer-state` (converted) | `skirmish` |

A file named for a layout id, such as `9ABC1234.sav`, is the frozen save of
that layout: the frozen save of the newest layout in the save history,
converted through the migration of the build that writes the layout. Once a
new layout's entry is at the end of `src/sim/snapshot/migration/history.rs`,
one command from the checkout root writes it and appends its line to
`SHA256SUMS`:

```sh
python -m tools.cargo_run -- test --locked -p vera20k-sim-snapshot --lib -- sim::snapshot::release_save_tests::freeze_the_current_layout --exact --ignored --nocapture
```

It needs no game files, and it does nothing when a frozen save already holds
the layout. It prints the file it wrote; the runner then reports that the
source changed during the tests and exits with status 2, since a run that
writes files is not a validation. Run the tests again to validate the new
save. Such a file has no row in this table or in the release tests: the
tests find every frozen save by the layout its header names, and the history
entry says what that layout adds. Commit the file with its checksum line.

The Kratos writer revision is in PR #5080. In a fresh clone, fetch it with
`git fetch origin pull/5080/head` before checking out `bc55c35e7`. The Wasm
modules writers are in PR #5183: fetch `pull/5183/head` before checking out
`a33fcac81` or `2e39b88dd`. The NPatch writers are in PR #5172: fetch
`pull/5172/head` before checking out `2e67ebaa8` or `fb29ff473`. The control points writers are in PR #5245: fetch
`pull/5245/head` before checking out `d17e45e42` or `b268ba798`. The client
modules writer is in PR #5251: fetch `pull/5251/head` before checking out
`0b918d053`. Fetch `pull/4576/head` for the driver-policy writer `c3609b58a`. The
`2e67ebaa8` row is the writer after NPatch left the build flags: its layout
`0xE5279FB2` stores each processed rules layer's NPatch key reads beside
Tiberian Sun's web fields, which `30e9a0f38` predated.

The ordinary worlds use `compat.map`, a flat 3×3 terrain and an authored
APC type. At tick 91 the Americans player has 1,000 credits. The pending
game-speed command changes the speed to 4 on the next simulation tick. The
tunnel world starts with an APC in a map tunnel. It uses the release's
movement fixture terrain and production entry and movement functions.
Source bytes stay fixed when the current writer
changes. The alpha scenario gives the two APCs the authored one-pixel
`COMPATGLOW.SHP` in a 3×3 canvas. The v0.4.0 Unlimbo path creates both glows,
and pointer expiry disables one before the writer runs. The historical reader
restores both and removes the expired glow on the next tick.

The sequence scenario registers one building, `POST`. Its idle animation adds
a real entry to the rules animation catalog. v0.4.0 hashed that catalog before
the SHP firing layout became part of each entry. The desktop test converts
it, executes the queued command, saves with the current digest and reloads
the result.

The image-states scenario registers the authored `COMPATGLOW` animation and
a `POST` overlay using the same picture. The writer at `eb05f451e` included
both types' image state in the rules digest before the alternate-theater ART
flag existed. Its test checks both registries after conversion.

The `1ec2905bba` writer is in PR #5250: fetch `pull/5250/head` before checking
out the revision. Its `0xC3475E7D` layout is the first with the NPatch launch
setting and NPExt fields; the sparse-state writer reads it at the same
positional bytes under layout `0xE0334F41`, and the map owner's writer under
`0xB3B99F82`.

`v0.4.3.sav` comes from the v0.4.3 release commit and shares that layout. The
`91a672bbb` writer on main adds the Wasm modules' house production state
(RFC 0001 0.3.0) and the cell each unit's sensor circle sits at, layout
`0x990DEC1E`. The `3d1927ff9` writer adds VERA's No Harvester Auto-Attack
match option, layout `0xD9EF86C1`. The `384dc4046` writer nests the world's
MapClass fields in one `WorldMap` at the same positional bytes, layout
`0xB3B99F82`. The concurrent Lightning Storms writer `272bc4f52` is in PR #5388:
fetch `pull/5388/head` before checking it out. It adds the extra storms,
layout `0xD7451610`. The VERA AI writer `96902ab33` adds the AI each House
plays, layout `0xE1C54EBA`. The commander writer at `7c6657113` uses layout
`0xCB17F74B` and retains each Brutal house’s controller and scouting state.
The extension-switch writer at `a37147b3f` stores each processed rules
layer’s Phobos key reads and the Phobos launch setting, layout `0xC6F91C13`.
Older writers stored neither: their games played with Phobos decided by no
key and the setting Auto, which the conversion restores. The RA2 Mode AI
writer `7f10b24a6` adds each BuildingType's base defense values, layout
`0xB7E15F39`, and `4a3b3ab31` combines them with the derelict power latch and
envelope manager stores, layout `0xAF527369`. Both are in PR #5673: fetch
`pull/5673/head` before checking either out. The airstrike marker-owner writer
`4ffbf189b5` adds the marker owner to the saved airstrike state, layout
`0xFA6F5E61`; it is the first writer after `4a3b3ab31` that changes the current
snapshot layout. The Phobos AlternateFLH writer `a91ae1cbb3` adds the sixth
`AlternateFLH5` port, UnitType extra-turret fields and `AlternateFLH` ART gates
to `WeaponOffsets` (PR #5731), layout `0x9F613D16`. The Phobos custom radiation
writer `9b32d6cbd2` keys active radiation sites by identity and records each
site's cells (`RadiationStateWire` and `RadSite.id`), and stores Phobos'
fallback Houses in every build (`Projectile.phobos_firer_house` and
`ProjectilePayload.source_house`), PR #5764, layout `0x914E4CE9`. The Phobos
DigitalDisplay and AutoDeath writer `f5624a8bac` stores each Techno's shield,
AutoDeath and PassengerDeletion clocks, `ShouldBeDead`, exit-revert latch and
first-placement flag (`Seldom`), the scenario's AutoDeath collection, each
House's limbo counts, each anim's invoker and each DigitalDisplay type's shape
history, PR #5835, layout `0x84A0D500`. Older objects convert with both clocks
unstarted, as a new object's, and with no shield, death verdict or first
placement. The Phobos Mission.Move writer `2fa56e65b` stores each House's
`OnlyTargetHouseEnemy` override with its resolved flag, and each team script's
`CloseEnough` distance and `MoveMissionEndStatus` (PR #5813), layout
`0xE22F31C7`. The AttachEffect runtime-switch writer `5c39b4800` stores each
Techno's AttachEffect list and no longer stores its derived stat cache, layout
`0xE3A9F9AE`. An older object converts with an empty list; the cache defaults to
identity and is rebuilt from the list on its next update. The bot seats writer
`05756bb86` stores the bot seat that plays each claimed house and that bot's
bits (`HouseClaim`), each module's bot file name (`SavedSlot::name`), and
appends `ModuleSource::Bot`, layout `0xDFF2CD6E`. Older worlds seated no bot:
their houses and modules convert with none. The Phobos shield writer
`c6e403ccd` stores each object's shield recovery modifier windows, live idle
animation and chosen `IdleAnim*` name, layout `0xDCC42271`. Older worlds
already held the shield timer envelope from #5835; they convert with no
modifier window, no idle animation and no chosen name. The Phobos ore-spawner
writer `0e5acfe8e` stores each TerrainType's ore-spawner extension in every
build, where earlier writers compiled it out
(`TerrainTypeReadState::spawns_tiberium_ext`, PR #6010), layout `0xCD11912E`.
Older worlds convert with the extension's constructor values: type 0, range 1,
growth stage 3, one cell per animation and no particle.

The Phobos PipScale writer `b6e9c163db` adds each House's four weed-storage
slots (`Economy::weed_storage`), layout `0xB79B9874`. The ore-spawner world
converts with four empty bales; older worlds also gain the ore-spawner
constructor values.

The per-factory queue writer `5b310138a` stores the orders waiting for a
factory (`ProductionState::demand`) and appends `FactoryHolder::PlayerBuilding`
and the three per-factory `Command` orders, layout `0xD0D3C2A0`. Older worlds
played without `[General] PerFactoryQueues=`: they convert with no waiting
order.

The Phobos falling-damage writer `868d0ea91` is in PR #6031: fetch
`pull/6031/head` before checking it out. It stores Phobos' `OnParachuted`
beside each object's fall state (`ObjectFallState::on_parachuted`), layout
`0xF1018E42`. No older world could raise it, so they convert with it clear.

The Phobos harvester-gathering writer `b60ed8ef4` is the merge of PR #6054 on
`main`. Its processed rules keep each VehicleType's three `OreGathering.*`
lists (`ProcessedType::ore_gathering`) in every build, layout `0x9991E97E`.
Earlier writers compiled the field out, so their worlds convert with the lists
empty: the stock gather animation they played.

The Phobos alternate FLH ports writer `5cf991de3` is in PR #6074: fetch
`pull/6074/head` before checking it out. Each type's weapon offsets keep
Phobos' own `AlternateFLHs` (`WeaponOffsets::phobos_alternate_flhs`), layout
`0xCFD71875`. No older writer kept the list, so their worlds convert with it
empty and, under Phobos, answer their ports as they played.

The Phobos crate-improvements writer `b4bac9ef9` is in PR #6066: fetch
`pull/6066/head` before checking it out. It stores `CrateRules`'
`free_mcv_present`, `CrateOnlyOnLand`, `UnitCrateVehicleCap` and
`FreeMCV.CreditsThreshold` (each VehicleType's `CrateGoodie.RerollChance`
is rules, not saved object state), layout `0xA0BBA6FD`. Older worlds convert
with the Phobos constructor values: `FreeMCV` absent, land-only off, cap 50 and
threshold 1500.

The `HealBaseNoScatter` writer adds the fifth value, layout `0xE73C0D54`, and
converts the older crate layout with an absent `HealBaseNoScatter` that plays
true. The merged writer stores both branches' fields, layout `0x84E58A65`, so a
save from either writer converts by filling only the field that branch lacked.
The `phobos-alternate-flh-and-heal-base` fixture was saved again from the
`HealBaseNoScatter` world through that merged writer; no single branch commit
contains both fields.

The airburst/splits writer stores each projectile's `Gravity=` policy and the
firer's captured FirepowerMult in every build, layout `0xFD8BB179`. Earlier
writers compiled both fields out, so their worlds convert with no type gravity
(the live Rules value) and an unscaled payload. The `phobos-airburst-splits`
fixture was converted from the merged world through this writer.

The `phobos-missing-cameo` writer adds Phobos' retained
`[AudioVisual] MissingCameo=` name, layout `0xF238D1CA`. Saves from the
airburst writer and every older writer fill the field with `XXICON.SHP`; an
empty string would clear the name instead of restoring the stock placeholder.

The `phobos-veinhole-weeds` writer adds the veinhole monster runtime, the cell and
centre indexes it owns, the per-animation `IsAnimAttached` source flag and the
attached-vein cell set, layout `0xEF6AD7E4`. Every older world fills no monster,
empty indexes, `false` and an empty set, which is the state a map without veinholes
played.

The `phobos-team-considered-as` writer adds each team definition's recruit map
(`TeamScriptVm::member_considered_as`), layout `0xE8034946`. Every older world
converts with no considered types, which is how those matches recruited.

The `phobos-timer-blink-color` writer stores Phobos'
`[AudioVisual] TimerBlinkColorScheme=` in the processed rules in every build,
layout `0xC63F75CC`. Every earlier world converts with the constructor value 5,
the third `[Colors]` entry the stock game blinks in.

The `phobos-keep-target-on-move` writer adds each unit's
`keep_target_on_move` latch, layout `0xEE93CC71`. Every older world converts
with `false`, which is how a stock Move command cleared the target. It predates
the prone-speed writer.

The `phobos-prone-speed-land-only` writer stores each processed type's Phobos
`ProneSpeed` multiplier and `SecondaryFireSequenceLandOnly` answer, layout
`0xEF9A0D92`. Every earlier world converts with both absent and the keep latch
false: the type answers from `[General]`, which is how those matches played.
It predates the destroy-anim writer.

The `phobos-destroy-anim` writer stores each processed type's Phobos
`DestroyAnim.Random` answer, layout `0xA0241FB6`. Every earlier world converts
with it absent as `None`, so the `[General]` answer keeps deciding. It predates
the merged writer.

The `phobos-prone-speed-and-keep-target` writer stores main's destroy-anim
reference, main's prone-speed fields and this branch's keep-target latch,
layout `0xA77BE06C` with the dev-overlay fields the frozen save check compiles
in. The `phobos-prone-speed-and-keep-target` fixture was saved through it. A
save from either branch writer converts by filling only the fields that branch
lacked.

The `phobos-deploy-direction` writer adds the eight Phobos `[VehicleType]`
deployment keys on each processed type to that merged layout, layout
`0x834E7BFD`. Every earlier world converts with the constructor values: no
directional animation list, the base animation visible and coloured by the
unit, reverse-on-undeploy and the unit drawer on, no deploy direction, no
pathfinding check and no land restriction.

The `astar-corridor` writer stores pending formation arrivals and
approach orders in `PathBatch`, layout `0xCC11C32D`. Older saves resume with
both maps empty and keep their queued searches and turn order.

The `move-together` writer stores active group pacing in `PathBatch`, layout
`0xBDCF5E7F`. Existing saves resume with no synchronized orders. Any formation
arrivals and vehicle files already in a save stay in effect.

The `adaptive-commander` writer stores the VERA AI profile and its current
strategy, layout `0xA4AA8C96`. Earlier commanders keep their existing
profile and resume with the default strategy. The migration tests cover
both an active search and an empty search in the binary format.

The `classified-cameos` writer stores the production class with a sidebar
object and a factory-specific order, layout `0xDAF7AA05`. Both are appended
tags. Existing saves keep their original orders, sidebar entries and AI
building queues. The migration tests also check that the earlier reader
rejects both new tags.

The `phobos-grinder-extras` fixture is the `classified-cameos` world converted
through the current writer's migration, which appends one zeroed
`BuildingPart::grinding_weapon` to every building.

The `phobos-terrain-animation` fixture is the `phobos-grinder-extras` world
converted through the terrain-animation writer's migration, which adds the
default `TerrainTypeReadState::phobos_terrain_ext` and the default
`TerrainAnimationState::animation_length`/`has_damaged_frames`.

The `phobos-chrono-teleport` writer stores each object's Phobos
`LastWarpInDelay` warp-in freeze countdown (`Seldom::warp_in_extra_delay`),
layout `0xCC1705D7`. Every earlier world converts with no freeze left, which is
the state those matches played for a warp that had already landed.

The `module-plan-orders` fixture is the `phobos-chrono-teleport` world converted
through the current writer's migration, layout `0xDFF4DA15`. A Wasm module's
Planning Mode house orders append four `OrderCommand` tags (`PlanWaypoint`,
`PlanConnectCell`, `PlanConnectObject`, `PlanCommit`) to the saved order
queue. Earlier saves keep their queued orders; their reader refuses the four
new tags. It is the current writer's frozen player save until the next layout
change adds another.

The `phobos-terrain-objects` fixture is the `module-plan-orders` world converted
through the terrain-objects writer's migration, layout `0xA82CEA1A`. It adds
`TerrainObjectType`'s `is_passable`, `can_be_built_on`, `has_crumbling_frames`
and `crumbling_sound`, the same three keys on `TerrainTypeReadState`, and each
live `TerrainObjectState`'s `crumbling` timer and `passable` flag. Every earlier
world converts with no key, no collapse and a blocking cell: the constructor
answer, which is how those matches played.

The `phobos-factory-restrictions` writer stores Phobos'
`ExcludeFromMultipleFactoryBonus=` on each structure's tracking facts, the
per-slot `Num*_NonMFB` counters (`HouseTracking::non_mfb_factories`) that the
MultipleFactory bonus subtracts, and the factory-plant restriction each base
reservation keeps (`RegisteredBuilding::plant_restrictions`,
`HouseBaseState::restricted_plants`), layout `0x954F3458`. Every earlier world
converts with all four empty, so no building is excluded, the bonus matches the
raw counters, and no reservation consumes a restricted plant, as those matches
ran.

The `wide-overlay-ids` fixture is the `phobos-factory-restrictions` world
converted through the overlay-id writer's migration, layout `0x85527908`. An
`OverlayCell` now keeps `[OverlayTypes]` ids above 254: the byte every earlier
writer stored stays as the id's low byte and `overlay_id_high` sits beside it.
Every earlier world converts with a zero high byte, so its walls, ore and
crates keep the id they were saved with.

The `module-attach-routines` fixture is the `wide-overlay-ids` world
converted through the attach-routines writer's migration, layout `0xA335AD26`.
It adds `ActionHeld::routines`, storing engine-side micro routines attached by
Wasm modules (`AttachRoutine` 1043). Every earlier world converts with an empty
routine map. It was the current writer's frozen player save until the next
layout change added another.

The `phobos-terrain-radar-color` fixture is the `module-attach-routines` world
converted through the radar-color writer's migration, layout `0x83E46828`.
It adds `TerrainObjectType`'s and `TerrainTypeReadState`'s `minimap_color`, each
live `TerrainObjectState`'s copy, and the same field on every saved
`ResolvedTerrainCell`. Every earlier world converts with no key, which is the
stock terrain-object radar color those matches drew. It was the current writer's
frozen player save until the next layout change added another.

The `vera-team-command` fixture is the `phobos-terrain-radar-color` world
converted through the team-command writer's migration, layout `0xE3FE9F4A`.
It adds `CommanderState::team`, storing each VERA AI commander's alliance
coordination report and canonical leader plan. Every earlier world converts with
empty team coordination state (`report: None, plan: None`). It was the current
writer's frozen player save until the next layout change added another.

The `phobos-drop-pod` fixture is the `vera-team-command` world converted
through the drop-pod writer's migration, layout `0xA9AA2420`. It adds
`DropPodFlight::start_frame`, storing the frame the pod locomotor began
carrying its Foot, and `ProcessedType::phobos_drop_pod`, storing each non-Building
TechnoType's Phobos `DropPod.*` overrides. Every earlier world converts with
frame 0 and unset overrides, so its pods use the Ares/stock globals. It was
the current writer's frozen player save until the next layout change added
another.

The `phobos-weapon-firing` fixture is the `phobos-drop-pod` world converted
through the weapon-firing writer's migration, layout `0xE1DC533C`. It adds
`TurretSelection::charge_turret_timer` for Phobos `ChargeTurret.Delays=` and
`InfantryMissionLeaf::skip_target_change_reset_sequence` for Phobos
`FireOnce.ResetSequence=no`. Every earlier world converts with an unstarted
charge-turret timer (keeping its saved rearm countdown) and a clear skip latch
(keeping every mission-target reset). It was the current writer's frozen player
save until the next layout change added another.

The `phobos-warhead-anim` fixture is the `phobos-firing-anim` world converted
through the warhead-animation writer's migration, layout `0xF09057D6`. It adds
`Seldom::wh_anim_remaining_creation_interval` for Phobos
`TechnoExt::WHAnimRemainingCreationInterval` and
`Simulation::warhead_anim_runtime` for per-warhead-type
`WarheadTypeExt::RemainingAnimCreationInterval` counters. Every earlier world
converts with count 0 and an empty map, so no animation-creation gate is
pending.

The `kratos-anim-damage` fixture is the `phobos-warhead-anim` world converted
through the Kratos anim-damage writer's migration, layout `0xF6CBDF0F`. It adds
the Kratos `AnimStatus` fields on each saved anim. Every earlier world converts
with an unstarted clock and false/None creator state.

The `phobos-parasite-grapple` fixture is the `kratos-anim-damage` world
converted through the Phobos parasite writer's migration, layout `0xEABF04B5`.
It adds `ProcessedType::warhead_parasite`, retaining each warhead type's
`Parasite.ParticleSystem`, `Parasite.DisableParticleSystem`,
`Parasite.CullingTarget` and `Parasite.GrappleAnim` reads, plus
`NativeRulesRegistryState`'s global `Parasite.DisableParticleSystem` and
`Parasite.GrappleAnim` values. Every earlier world converts with no overrides,
the stock `SQDG` grapple animation and the `infantry` culling target.

The `phobos-jumpjet-overrides` fixture is the `phobos-parasite-grapple` world
converted through the Phobos warhead Jumpjet override writer's migration,
layout `0xEE1DA9BB`. It adds `ProcessedType::warhead_jumpjet`, retaining each
warhead type's nine nullable `Jumpjet*` overrides. Every earlier world converts
with all nine overrides unset, so each lifted target keeps its own TechnoType
Jumpjet block. It was the current writer's frozen player save until the next
layout change added another.

The `phobos-mind-control-threat-delay` fixture is the `phobos-jumpjet-overrides`
world converted through the Phobos mind-control threat-delay writer's migration,
layout `0x9D4F5675`. It adds `MindControlLink::controlled_threat_frame`, the
absolute frame through which the victim's original side ignores it as an
automatic target. Every earlier world converts with zero, no pending delay. It
was the current writer's frozen player save until later layouts added fields.

The `phobos-anim-weapon-attach` fixture is the `phobos-mind-control-threat-delay`
world converted through the Phobos animation weapon and attachment writer's
migration, layout `0xAD359A08`. It adds `AnimObject`'s cached Phobos firepower
multiplier and attached-animation position mode. Every earlier world converts
with a multiplier of `1.0` and the `default` position mode. On load, an
attached animation rederives its position mode from its current type while
Phobos plays; without Phobos the cached position returns to `default` and the
multiplier to `1.0`, and an invoker absent from the entity table is cleared
while its house stays.

The `phobos-anim-crater-detached-report` fixture is the
`phobos-mind-control-threat-delay` world converted through the Phobos anim
crater ore destruction and detached report writer's migration, layout
`0xE42D2EFF`. It adds `AnimTypeReferences::detached_report`, the resolved
independent `AnimTypeExt::DetachedReport` sound cue. Every earlier world
converts with `None`, no detached cue.

The `phobos-anim-weapon-attach-and-crater-detached` fixture is the
`phobos-anim-weapon-attach` world converted through the combined Phobos anim
writer's migration, layout `0xB77BFB4D`. It carries both the attach fields and
`detached_report`; every earlier world fills the missing field with its default.
It was the current writer's frozen player save until the Kratos layout added a
field.

The `phobos-shield-transfer-state` fixture is the
`phobos-anim-weapon-attach-and-crater-detached` world converted through the
shield transfer-state writer's migration, layout `0xECAC4C4A`. It adds
`ShieldState::attached` (true for shields applied by `Shield.AttachTypes`,
false for innate `ShieldType=` shields) and `Seldom::saved_shield`, which parks
a live shield while a type conversion target has no shield. Every earlier world
fills `attached` with `true`, matching the old writer's hardcoded transfer
answer, and parks no shield. It was the current writer's frozen player save
until the Kratos layout added a field.

The `kratos-aircraft-pitch` fixture is the `phobos-shield-transfer-state` world
converted through the Kratos aircraft-attitude writer's migration, layout
`0xE752322A`. It adds the optional `GameEntity::kratos_aircraft_attitude`
record storing a voxel Fly aircraft's pitch, target, location and type id.
Every earlier world converts with the option absent; the record is also hashed
into world state when active. It was the last frozen save converted by hand.

The Kratos AttachEffect writer adds `Seldom::kratos_attach_effects`
(`KratosAeState`, hashed into world state when active),
`AnimObject::kratos_visibility`, `AnimDrawRuntime::kratos_translucent`, and
`NativeRulesRegistryState::kratos_attach_effect_types`, layout `0x8702DB0C`.
Every earlier world converts with empty identity AE state, clear anim
visibility and translucency, and an empty `Some(KratosAeCatalog)`; the catalog
field converts to its constructor value, not `None`. It is the current writer's
frozen player save.

The `a17a144ca` fixture represents a unit after Chronosphere arrival with a live
erase head and a clear warp-out flag. The shooter still holds its Attack order.
Loading and applying the queued tick-92 speed change leaves the unit able to act
and advances the shooter's erase progress from 1000 to 992. Both sides of the
link survive the next ordinary save and cold reload.

To reproduce a fixture, create a detached worktree at its writer commit. Run
the following from that worktree with your current checkout available at
`/path/to/current`. The helper stages an authored scenario and the revision's
desktop resource binding functions in this disposable checkout. It also
enables the tagged tube setup for the v0.3.9 transit case. It leaves the
revision's serializer, deserializer and restoration behavior intact.

```sh
python -m tools.prepare_checkout
python /path/to/current/tools/save_compatibility/writer/prepare.py
python -m tools.cargo_run -- build --locked -p vera20k-core --features test-support --bin snapshot-layout
python -m tools.cargo_run --resolve snapshot-layout --profile debug
```

Invoke the resolved executable with a new output path and the mode from the
table, for example `<executable> v0.4.0-alpha.sav alpha`. Each run checks the
restored world and the next command. It also writes the source layout trace to
`target/save-fixture-writer/layout.txt`. In the v0.3.8 writer the processed rules
serialize their type families from a HashMap. Two independent writes put
Animation first in one file and Vehicle first in the other. Their headers,
rules hashes and restored results matched. `SHA256SUMS` identifies the
specific bytes frozen for the tests.

The `units` case holds four objects written by the v0.4.9 release commit: a
mind controller with the enemy APC it captured, and a cloakable tank ordered
to attack an enemy vehicle. The ordinary worlds hold no object, so this save
is the one that shows how that release stored its objects: manager records in
the envelope, not on each object. The writer and the desktop loading test
check the capture, the cloak and the order before and after the next tick.

The `commander` case uses the game's compressed save format for a partially paid
APC in Brutal VERA's vehicle queue.
The writer and the desktop loading test check that the APC, its progress and
its unpaid balance survive loading. The production test also exercises a
script taking over the same queue during construction.
Two runs can store the processed INI keys in a different order. The checksum
identifies the committed save.

