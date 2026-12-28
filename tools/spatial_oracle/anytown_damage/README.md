# Physical Anytown concrete ground-bridge evidence

This packet preserves twelve bounded native witnesses for the stock **Anytown,
Amerika (2–4), `XMP03T4.MAP`** concrete low bridge. It executes original
active-retail `gamemd.exe`.
The damage machines check the complete mapped `.text` remains
`4cd5557a7490debc493ff965afc4483d8d2f1065f434f6b665cbb8fc4835b0cc`.
These are bounded native executions. The navigation addition includes a saved
production comparison for four states; no witness certifies the whole bridge
mechanism or executes the full native scenario loader.

## Shared native scenario harness

Although this directory is named for its original Anytown bridge packet, it is
also a shared owner for the rest of `tools/` (listed in the
[spatial shared fixture owners](../README.md#shared-fixture-owners)):

- `mission.py` and `foot_missions.py` provide the native `Mission` and
  `FootMissions` scenario/runtime boundaries used by other mission producers.
- `mtnk_attack.py` exports `prepare`, `sound_inputs` and `layers`;
  `navigation.py` and `navigation_inputs.py` export `Navigation`, `Inputs`,
  map/tile binding and navigation setup; `unit_unlimbo.py` exports
  `initialize_unit_geometry` and `GEOMETRY_CALLS`; `next_family_native.py`,
  `inputs.py`, `publication.py`, `anytown_occupants.py` and the other helper
  modules are reused by the same producers.

Consumers include `tools/input_oracle/`, `procedural_drawing_oracle/`,
`projectile_oracle/`, `sidebar_oracle/`, `superweapon_oracle.py`,
`tools/spatial_oracle/` families such as `fv_cell_attack/` and
`shrapnel_damage/`, and shared test/tool code. An edit here can change every
importer's inputs and published vectors. Follow the
[shared fixture validation instructions](../README.md#shared-fixture-owners)
before publishing.

Keep the existing module paths stable: receipts and sidecars record them as
provenance (for example `shrapnel_damage/navigation_restore.meta.json` names
`navigation_owner`, and cross-packet metadata hashes `navigation.json.gz`).
If shared code is ever extracted, keep the old module paths working as
replay-compatible entry points and preserve the published path strings.

## Witnesses and boundaries

| Runner | Executed original behavior | Main excluded boundary |
| --- | --- | --- |
| `next_family_native` | Overlay registry/constructors and complete `5FE770 → 5F92D0 → 410A60` readers for both ordinary families; TEMPERATMD scalar/ordinal reads; intact `519C07 → 573540 → 57F440 → 580600` from both authored huts | Already-admitted Engineer frame; no admission, mutation, common Engineer suffix, or scenario load |
| `anytown_geometry` | Two `57CCF0` calls, concrete walker `57D530`, propagation `57ED00`, neighbor `57CBE0`, endpoint `57DAF0`, untagged `575EE0`, then `573540` repair and repeat repair | Recalc/connectivity/hierarchy callbacks; supplied empty lists and scalar state |
| `anytown_resident` | Same chain plus actual `47D2B0`, `47CA80`, `483C80`, `5471B0/547150` and empty `487A10`; initial Recalc of 21 span and two Water cells | Supplied pristine TMP heads and initial zone planes; connectivity/hierarchy callbacks |
| `anytown_admission` | Selected MTNK/105mm/AP/BridgeStrength readers and `489E87..48A2C4` bridge admission through the real driver, Recalc, empty residents and repair | Supplied interior area frame, enabled Scenario flag, damage argument and seed; Detach callback; attempts are not shots |
| `anytown_occupants` | Seven MTNK compositions through both damage stages; real CanEnter, Drive AtCoord, damage, kill, Mark, cell/Logic/Display removal, Restore and Detach; four JUMPJET mode controls | Supplied active object/list/head/House/mission state; animation/audio requests; JUMPJET controls stop before Infantry damage |
| `mtnk_attack` | Selected retail rules/ART/SOUND readers, weapon selection, full Unit/Techno FireAt, Bullet/Anim AI, Detonate/AreaDamage, concrete mutation, empty residents, Detach and admitted repair | Frozen v1 supplies ART[MTNK] FLH; host scheduling and source lifecycle; empty live registries; audio device/Main RNG; full graphs and Engineer prefix/suffix |
| `navigation` | Original type readers, Terrain constructors/placement, all physical Cells/Recalc, complete `56C510` connectivity and `581F90` hierarchy, collapse/repair incremental updates and 28 direct MTNK CanEnter calls | No full scenario loader, ordinary Move/head lifecycle, live bridge occupants |
| `hut` | Both authored hut coordinates in three bridge states through original `574000 → 5749C0 → 575BA0 → 57CCF0`, live retries, RNG and animation requests | Supplied entry to Map controller; Anim constructor and graph callbacks; full Bomb/Building lifecycle; X-axis and fallback instruction-only |
| `hut_cursor` | Eight full `587410` queries on both physical huts, before damage, after first damage, collapse and original repair; all candidate selection and directed concrete overlay walks | Direct cursor-controller entry; no Mouse/UI/Engineer caller or structural records; other axis instruction-only |
| `mission` | Full source constructors/Unlimbo/Event, live Unit/Foot/Techno/Mission/Bullet/Anim callbacks, collapse target release and deferred retirement | Seed0 supplied before construction; single supplied House/crop; other global/world phases; audio device/Main RNG |
| `mission_counter` | One native Unit tick with ordered Commence/reset/Techno increment, plus original Unit/Infantry instruction and vtable readback | Supplied historical-v7 retained boundary; Infantry readback only; no whole-world RNG interleaving |
| `mission_interleaving` | Original selected Logic1..11, including first launch/impact, under v8 true-draw receipts; actor and complete RNG comparisons | Terrain prefixes execute original Next directly; Terrain bodies/cadence and whole-native ScenarioLoad excluded |

Ten runners have a `.json.gz` result; two supplied-production mission comparisons
use uncompressed JSON. Every runner has `.meta.json` provenance with addresses,
assumptions and substitutions. Missing reached native dependencies fail the replay.
The promoted [`mission`](mission.md) extension preserves its original seed-0
payload and adds separate historical-v7 and current-v8 comparisons. The frozen
[`navigation`](navigation.md) and [`hut`](hut.md) additions have separate
promotion and replay receipts, now checked by the common validator.
The separate [`hut_cursor`](hut_cursor.md) addition has its own frozen packet;
the earlier six-case hut native outputs remain unchanged.

## Physical family, inputs and initialization

The map comes from `multimd.mix`, entry `0xCD0DDEF2`, 156,269 bytes, SHA256
`7a390de363f79743dd54897a49302869a795f839f3387ff03e8c0b70a519e17e`.
It is TEMPERATE, Size `0,0,80,85`, LocalSize `5,5,70,73`; native normalization
leaves those bounds unchanged. The selected span is x86..88, y51..57, authored
level 4, with frame bytes 0/1/2 across its width. Huts are at (85,58) and (89,51).
The physical map starts healthy. No damaged map is substituted.

Native IDs 205..232 are `LOBRDB01..28`, Name `Concrete Low Bridge`, selected by
ordinary repair controller `573540`. IDs 74..101 are `LOBRDG01..28`, Name
`Low Bridge`, selected by `570050`; those are the Shrapnel wooden family.
Legacy helper names `high`/`low` distinguish the overlay families, not deck
height. Anytown's selected concrete low span does not acquire a structural Deck
or Tube stamp in these witnesses. Both intact repair-controller hut calls in
`next_family_native` are no-ops with no RNG change; `hut` exercises the separate
damage controller. Family material does not establish TEMPERATE rendering parity.

Exact lexical caches supply physical RULESMD, absent LANGRULE, active
MPBattleMD.ini and the selected map. Original lookup/scalar/type readers run;
physical INI parsing and full native Rules chronology do not. The reused Rules
bootstrap first reads its original Shrapnel scalar setup; the explicit Anytown
family pass follows. Anytown has no selected General/land override. Native
CliffBack starts at the constructor's 0, as the production missing-key
default does; the selected retail layer explicitly supplies 2. The `mission*`
and `mtnk_attack` sidecars, and the producers that write them, still call
this a follow-up; that text predates the production change, and
`receipt.json` pins the sidecars.

For the first six witnesses and `hut`, the original theater scalar readers and
ordinal projection run, but ordinal
iteration, file admission and cumulative loaded count are supplied. Physical
Water09..13, Shore01/02/17/18 and Proad02 TMP bodies come from
`ra2.mix → isotemp.mix`. Their pointer tables are relocated; pristine type heads,
unused animation fields and initial zone planes remain supplied. Raw zone stride
is **166 = 80+85+1**. `navigation` independently derives every physical Cell's
class/level and the full graph through original initialization and update bodies;
its separate native-loader and actor boundaries are described below.

## Recorded native outcomes

For center column x87, all three width members of the affected rows change:

| Stage | y53 | y54 | y55 | Driver AL |
| --- | --- | --- | --- | --- |
| Authored | 217 | 216 | 216 | — |
| First direct damage | 218 | 220 | 219 | 0 |
| Second direct damage | 221 | 232 | 222 | 1 |
| Repair, native MapGen seed 0 | 215 | 215 | 216 | — |

The first driver call mutates nine cells despite returning false. The second
also runs endpoint notification for (87,51)/(87,57). Recalc changes the middle
strip **Road/zone0 → Water/zone4 → Road/zone0**. Neighboring damaged rows remain
Road. Physical frame bytes and healthy cross-width variants remain unchanged.
Repeated repair is a no-op. The direct damage calls consume no RNG; repair makes
three native MapGen `(0,3)` requests yielding 1,1,2. Complete stream states remain
in the references. A recorded repair return register is not a Boolean result.

Propagation processes rows 53/55 before the hit row 54. Each row processes
center, negative-X, positive-X identities. The hit row invokes `487A10` with
low-byte mode 1 even during first damage while still Road; propagation and repair
use 0 in this sequence. Native `487A27` reads only the byte: raw stack 256 is
false, not true. The resident list caches Next before a callback; neighboring
lists reread Next afterward. Selected cell identities are also reread through
the native two-pass 5×5, X-major/Y-minor scan.

The MTNK cases retain the physical UnitType postpass `7476D3..747711`:
`+D28` is Crusher, and physical `Crusher=yes` derives Track SpeedType 1. A tank
on (87,54) survives first damage, then CanEnter 7 causes a copied-health 300
Super C4 packet on collapse, with null attacker/house, ignore-defenses and arg6
true. It reaches HP0, Alive0, Limbo1, Mark0, one loss, one deferred removal and
zero owner type count. A tank on Road (87,53) retaining an AtCoord head on
(87,54) also dies; the executed DriveStop changes fraction 0.75 to native
0.30000001192092896 and retains the head. These retained heads are supplied,
not produced by normal movement in this packet.

With two resident members, both die because Next was cached. With two supplied
neighboring heads, only the first dies: removal clears its Next before the
neighbor scan rereads it. These are list-order controls, not proof of ordinary
stacked placement. A stationary northern tank survives collapse. Actual Detach
restores the suspended mission/target before checking the live target again:
a replacement target survives, a restored same target is cleared. The object
array is supplied; Team, patrol and airstrike cases are outside this witness.

Each covered MTNK death requests one Main Next for DieSound, even with one
entry; Scenario requests `(0,1)`, `(0,14)`, then Next, producing 1,6 and the
recorded explosion choice. The constructor request for DBRIS7LG is at Z+20;
S_BRNL58 is at current XYZ. Anim `421EA0` and sound `7509E0` stop at request
boundaries, so this is not the complete spawned-effect lifetime/RNG trace.
RadarCombatFlash uses frame 1000 and duration 49; raw timer padding is not
gameplay authority. The Foot640 timer remains zero in these controls.

JUMPJET's actual type/constructor prefix and Infantry CanEnter execute. Modes
0/256 skip damage; 1/257 reach the actual `517FA0` entry with a copied 125-HP
Super packet. The positive mode tests the Techno/type JumpJet flag, not Unit
class identity. Full JumpJet damage, flight/landing and cleanup are excluded.

## FireAt composition and scheduling limit

The isolated admission witness reads MTNK Primary105mm, Damage65, Cannon/AP,
AP Wall1 and BridgeStrength1500 from constructor1000. Its isolated seed-0 area
continuations damage on attempt3 and collapse on attempt14, with 14 ranged
requests and 15 raw Scenario words. Those attempts are **not** ordinary shots.

The frozen v1 `mtnk_attack` witness supplies a stationary source on Road (87,50),
target (87,54), facing and multipliers 1. It runs
`746CD0 → 740FD0 → 741340 → 6FDD50 → 6C5090 → 468670 → 4666E0 → 468D80 →
4690B0 → 489280 → 57CCF0`, then the actual animation/retirement and repair
suffixes. Its supplied ART `[MTNK]` FLH is (190,25,120): v1 omitted the ObjectType
Image reader and retained the constructor's MTNK image name. Actual retail
RULESMD `[MTNK] Image=GTNK` resolves ART `[GTNK] PrimaryFireFLH=150,0,100`.
The separate promoted [`mission`](mission.md) witness establishes that corrected
binding through original `5F9335/5F933B` and `715D94..715DCF`.
The v1 trajectories/timings below remain frozen evidence for their supplied
input and do not establish the ordinary retail MTNK muzzle binding.
The weapon speed postpass runs before each
Gravity reader: initial speed67 at Gravity3, later speed95 at Gravity6.
Original area initializer table `812A40` is required independently of the
Bullet/Cell tables; all three height-unit globals become 104.

Original SpecialFlags constructor `6B8AE0`, called by Scenario at `6833EE`, sets
0x8088. The complete map reader `6B8CA0` with supplied GameMode5 preserves its
DestroyableBridges 0x8000 bit: the physical map's key exists, but the reader group
is skipped outside campaign/map-editor. The covered ordinary AP admission draws
`(1,1500)` and succeeds only below effective damage; equality fails. Overlay232
is outside that concrete admission range.

The supplied schedule makes 19 FireAt calls, beginning at frame0 and each prior
native rearm deadline; impact is 10 frames later. First impact frame10 rolls38
and changes geometry without Detach. Collapse impact frame1108 rolls47, changes
land to Water, executes Detach and selects **H2O_EXP2/ExplosionWaterMed**; the
preceding 18 impacts select S_CLSN22/Explosion14. These are selected native type
and sound identities, not rendered or audible parity.

Each shot covers rearm `(0,2)` at return PC `6FD0B5`, bridge `(1,1500)` at
`48A2A4`, then post-detonation cluster distance `(256,512)` at `46905C` and raw
scatter Next at `49F444`. The Cluster1 branch still consumes those successor
draws. There are 76 Scenario requests and 102 raw Scenario words; three later
MapGen words bring the cross-stream recorded raw total to 105. Repair at supplied
frame1140 consumes the same three MapGen variants. Complete states and rejection
retries are retained.

**Nineteen is not an ordinary match shot count.** The host visits the active
bullet, a snapshot of current native animations, and the deferred-retirement
drain once per frame. Foot/Unit/Mission/Logic scheduling and other world activity
are absent from this v1 witness. The separate `mission` extension executes
Foot MissionAttack `4D4DC0`, including its Scenario `(0,2)` call at `4D4EA6`,
in the selected live native Unit/Logic continuation. The source
is absent from global target-detach lists and therefore remains targeted after
the actual Detach body. Full live source target release is covered separately by
the occupant controls, not by this host-scheduled firing trace.

## Whole-map navigation and bounded hut additions

[`navigation.md`](navigation.md) preserves the complete original navigation
composition for all 13,515 physical Anytown cells. Original input readers,
Cell/Terrain constructors, placement and Recalc establish classes and heights;
original connectivity/hierarchy builders and collapse/repair updates then
produce all graph planes and ordered records. No VERA class planes, graph IDs,
edges or CanEnter results are supplied. The four native states are healthy,
first-damaged, collapsed and repaired, with 28 direct MTNK admission probes.

[`navigation_comparison.json`](navigation_comparison.json) records equality
against the four `concrete-v8` loaded/first-damaged/collapsed/repaired production exports:
all class/level/base-ID planes, raw movement rows, three graph-ID planes and
padding, complete ordered graph records, all allocated live levels/slopes and
77 representative Cells per state. It does not compare runtime object
occupancy or RNG across the different caller
boundaries. The comparison remains the navigation owner's saved result; package
manifest checks do not rerun the game or re-establish that comparison.

[`hut.md`](hut.md) records six original controller executions, using both
physical huts and zero, one or two preparatory `57CCF0` calls. Both select a
Y-axis sweep beginning at (87,54); hut (85,58) walks Y54,53,52,51 and hut (89,51)
walks Y54,55,56,57. Healthy/first-damaged/collapsed cases make respectively
7/6/8 primitive calls, 12/12/9 animation requests, 48/48/36 Scenario ranges and
55/55/41 raw words. Requests stop at the Anim constructor boundary, and the
entire 180-cell final state agrees across starting stages for each hut.
The active concrete caller sites are Bomb `438982` and Building update
`44031B`; nearby `43896A/440301` call wooden `574C20`. The existing fallback
can call `57CCF0` through `587180` at `58720A`, but that route and X-axis
`575870` remain instruction-only on this stock span.

[`hut_test_vectors.json`](hut_test_vectors.json) is an uncompressed Rust-facing
projection of those six native cases: `cases[*].result.rng_before/rng_after`
contain complete immediate-hut stream states, `final_bridge_cells` contains all
21 cells sorted Y then X, and `animation_requests` contains the seven native
constructor arguments in call order. Reproduce or independently check it with
`python -m tools.spatial_oracle.anytown_damage.hut_test_vectors --write/--check`.
The shared uncompressed oracle publication owner checks the projection, and
the generator first verifies its complete frozen native source payload hash.

[`hut_cursor.md`](hut_cursor.md) executes original `587410` over healthy,
first-damaged, collapsed and repaired inputs at both huts. AL is **0,0,1,0**
for each hut. Unlike the damage controller, it scans every candidate in
Y-major/X-minor order and retains the last match: (87,57) for hut (85,58),
(88,53) for hut (89,51). Both then walk +Y before -Y and detect the collapsed
232 strip. All eight queries preserve complete Cell memory, RNG and frame.
The native tile gates still precede overlay gates, but structural-record and
other-axis paths are outside this physical witness.

## Promotion, ownership and replay

[`promotion.json`](promotion.json) records original file, metadata and
canonical payload hashes, plus the published payload hash. It pins the four
frozen external manifests/receipts whose 67 declared files were checked unchanged.
Those originals are preserved. The archive census, rendered family-art examples,
raw disassemblies and work-in-progress follow-ups are not replay dependencies
and are not republished here.
[`navigation_promotion.json`](navigation_promotion.json) and
[`hut_promotion.json`](hut_promotion.json) additionally pin their frozen
external originals. The native navigation reference and runner remain unchanged;
its saved production comparison and receipt now include repaired v8 output.
The common receipt covers all twelve witnesses and two uncompressed Rust
projections. The cursor's separate
[`hut_cursor_promotion.json`](hut_cursor_promotion.json) pins its original packet.

All native values remain exact. Only copied lexical INI dictionaries/lines at
the explicitly listed projection paths are replaced by canonical SHA256 hashes.
The ten compressed native references use canonical JSON and deterministic gzip
with no timestamp or filename. Each of those runners verifies its **original unprojected payload**
before calling the existing Shrapnel `packet_io` publication owner. Even
`--write` rejects a changed native value or copied lexical input. Original
addresses, assumptions and boundaries remain in the metadata.
Hut publication additionally hashes `animation_inputs.layers[*].source_lines`;
all native read results, requests, cell stores and complete RNG states remain.
Mission publication additionally hashes its MissionControl/country/side lexical
inputs. The v7 counter comparison guards the exact frozen native projection;
the v8 replay compares original execution with SHA-pinned production inputs.
These two uncompressed comparisons retain their distinct continuation limits.

The existing shared MAP pack decoder owns physical parsing. Its new
`decode_cells` entry point replaces the repeated external stock decoder and the
Shrapnel wrapper's duplicate loop. Every authored field for all 13,515 Anytown
and 13,366 Shrapnel cells was compared with the prior decoder. Shrapnel's wrapper
still omits its previously unrepresented ice field. Its four saved output
hashes are unchanged.
`packet_io.finish_vectors` adds optional promotion/projection arguments with
unchanged defaults. No native emulation logic was moved into a second owner.

Use Python 3.10+, Unicorn/Capstone from
[`tools/native_oracle.md`](../../native_oracle.md), and liblzo2. Set
`VERA20K_GAMEMD_EXE` to the original retail executable, or use the shared
oracle's `RA2_DIR` lookup. Extract the exact files in
[`retail_manifest.json`](retail_manifest.json) into the two declared **separate**
flat local directories. `VERA20K_SHRAPNEL_INPUTS` supplies the original sparse
reader bootstrap; `VERA20K_ANYTOWN_INPUTS` supplies the Anytown MAP/TMP/selected
SHPs. Keep LANGRULE absent, and do not enrich the bootstrap cache with Anytown
SHPs; the attack runner admits them at its original boundary. No proprietary
MAP, TMP, SHP or INI bodies are included in the repository.
For `navigation` and the common validator, also set `RA2_DIR` to the physical
game directory. The five archive hashes are bound in the manifest's separate
`archive_roots`; `cryptography` is required by the shared MIX reader. The
original `inputs()` result stays limited to the two sparse asset roots, so
adding navigation cannot silently change the older witness or hut payloads.

From the repository root, after setting those environment variables:

```sh
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=. python -m tools.spatial_oracle.anytown_damage.validate_packet --refresh-receipt
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=. python -m tools.spatial_oracle.anytown_damage.validate_packet --check
```

The second invocation is independent and read-only. The explicit refresh stages
all twelve native witnesses and two Rust projections through their existing
publishers. It requires unchanged native payloads and sidecar evidence; only a
sidecar's recorded replay command and runtime versions may change. After every
replay and input/artifact stability check succeeds, it updates those sidecars
and publishes the aggregate receipt last. It never writes golden payloads. A
failed or interrupted publication leaves the old receipt as a strict check
against partial updates.

Each runner still accepts `--check`/`--write` individually with `python -m`;
omitting the flag means check. `--manifest-only` is read-only, skips native replay
and still checks both Rust projections. It cannot be combined with refresh.
Python optimization (`-O`) is rejected because inherited packet witnesses still
use assertion guards.

The aggregate receipt binds the packet's data files: the twelve witnesses'
native payloads and sidecars, promotions, receipts, inputs and projections.
Other producers' corpora in this directory, Python sources and Markdown are not
packet artifacts. Frozen navigation/hut/cursor/mission receipts
retain their original bytes, commands, times and claims. Their native payloads,
promotions, input snapshots, instruction bytes, summaries and saved production
comparisons remain exact guards; their sidecars may since record a newer replay.
Replaying native witnesses does not repeat those historical production
comparisons. The receipt contains portable relative paths and verified external
input identities. Inspect compressed results with `gzip.open`
and `json.load`.

[`validation.json`](validation.json) records this promotion's actual replay and
shared-helper checks. It establishes packaging equivalence, not production
closure. Its addition record distinguishes the new hut replay, preserved
navigation replay/comparison and common manifest checks. The mission addition
separately records three native write/check pairs and the v8 supplied-interleaving
comparison. Whole-world scheduling, ordinary movement/head timing, Engineer
admission/lifetime, full hut and native map loading, downstream animation/audio,
rendering/radar and save/load still require their connected implementation witnesses.
