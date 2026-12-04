# NPatch compatibility

NPatch is a long-standing binary patch for Yuri's Revenge that predates the DLL-based Ares and
Phobos extensions. VERA20K implements the supported behavior in Rust. NPatch is in every
build and switches on from a game's data, like Ares: adding `NPatch=yes` to the Rules layers,
the selected mode or the map turns the extension on; a single feature key turns on only that
feature. The global bug-fix chains need `NPatch=yes`.

```ini
[General]
NPatch=yes
```

`[General] NPatch=` is the explicit master switch. `yes` turns every NPatch path on even
when no NPatch-only key is present; `no` keeps them off even when one is; absent leaves the
answer to the keys below. The key is a plain read, so its own presence never turns NPatch on.
The log names either this answer or the deciding NPatch-only key.

"NPatch" here names the family: CnCVK's original NPatch and its SE/AE editions, LH_Mouse's
2011 NPExt extension on top of them, and the current NPSE 2.0 continuation. NPExt is newer
than the original NPatch but older than NPSE 2.0 #359 (2026-07-07); `NPatch=yes` turns on the
implemented family, not a claim that every later NPSE build is ported.

Bug-fix chains are stricter: `RuleSet::npatch_fixes` is on only with `NPatch=yes`. An
individual NPatch key turns on its own feature paths (the canopy, AI queue or build-limit
behavior it names), not every NPExt fix. `NPatch=no` or an absent master key keeps the
fixes off while their automatic feature detection still runs.

The player's launch setting, `[VERA] NPatch=Auto|On|Off` (Options → Game Options →
Extensions), is the stronger outer answer and holds from one start to the next. **On**
plays every NPatch feature and NPExt fix, `[General] NPatch=no` included; **Off** ignores
the global and every feature key; **Auto** keeps the data answer above. The processed
rules carry the setting, so a save, a replay and every peer reach the same answer, and the
effective switches are part of the network agreement (`settings.npatch` and
`settings.npatch_fixes`); the loaded match's start also compares the NPatch answer a
map or mode can change.

Without the global key, `rules::npatch_switch` decides per game from any key only an NPatch
reader found (`VehicleParachute`, `DisableParallelAIQueues` or its ext173 name
`DisableAIParallelProduction`, `EnableAIBuildLimitation`, a TechnoType's `AIBuildLimit=`,
a BuildingType's `AIPlanningCount=`, `OverlayWalls`, `PlayableCountries`, and
`SideGateOne/Two`). Retail data holds none of them, so a retail game plays as gamemd.
There is no build feature: a plain `cargo run` carries the code, and a mod that ships
`NPatch=yes` or NPatch keys plays NPatch.

## Extra sides without Ares

`[Sides]` already registers a fourth and later Side; a Country's `Side=` selects it. While
NPatch plays and Ares is off, VERA reads the same Ares per-Side section for every Side from
index 3 on. The section name is the `[Sides]` key (`[Fourth]`, `[Fifth]`, ...), and the
fields are Ares' own names:

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

These are not NPatch aliases: a game with Ares reads them the same way, and a game with
neither extension reads none and keeps the stock paths. `Sidebar.MixFileIndex=4` loads
`sidec04.mix`, `5` loads `sidec05.mix`, and so on; a Side without it uses its initialized
value. There are no NPatch `Fourth*`, `FourthLoad`, `[Maximums] _StillUseYuriUI`, EVAMD
`Fourth=`, S04/MP04 or `sidec04` defaults. When a key is unset, the Ares initialized value
remains (the Yuri row for sides 3 and later). Set the Ares key on that Side when a
non-stock file or color is wanted.

`NPatch=yes`, the launch setting **On**, or one of NPatch's own keys enables the extra-Side
reader. The Ares SideExt keys alone do not turn NPatch on, so an Ares mod is not mistaken
for NPatch.

NPatch supplies the options Ares does not:

```ini
[General]
; side-indexed lists for the third and later Sides (sides 0/1 keep stock gates)
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` entries map the Side at the same index to its wall overlay; missing entries
keep the stock GAWALL, NAWALL, Yuri-wall and fourth-wall fallbacks. The same list also
answers ordinary wall queries and spark collision. `SideGateOne/Two` are side-indexed gate
lists: an empty comma slot keeps the index, so `SideGateOne=,,YAGATE,FGATE,XGATE` puts
`YAGATE` on side 2, `FGATE` on side 3 and `XGATE` on side 4. A gate stands on its own
house's wall when the overlay is that Side's `OverlayWalls` entry, and a damaged wall of the
matching overlay may be rebuilt. `PlayableCountries` is the highest Country index a Random
draw may reach; absent keeps the stock `9`. It caps the stock draw and, while NPatch plays,
the Ares weighted draw too. These keys are NPatch-only, so their presence turns NPatch on;
the extra-Side Ares keys above do not.

Without Ares, an AIMD `AITriggerTypes` side token uses the same Ares mapping: token `N`
admits only side index `N-1`, so the fourth token admits side 3; stock still treats tokens
outside 1-3 as unrestricted. A save keeps each House's Side index, and loading a
fourth-or-later Side save into rules with fewer allocated Sides is refused before Houses
restore, instead of indexing past the rebuilt registry.

The older automatic example remains valid:

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

The keys the processing passes read travel with the processed rules
(`ProcessedRulesLayers::npatch_inputs`), so a save, a replay and every peer decide the same
answer from the same files. A save written before the switch existed converts with an empty
read list and keeps NPatch off, as those matches played ([save compatibility](save-compatibility.md)
lists each layout).

`[General] VehicleParachute=` chooses the canopy for airdropped non-infantry, falling back to
`Parachute=` when unset. Infantry keeps `Parachute=`. The name uses the retained animation
reference and asset-loading owners, including empty-layer retention and `none` clearing.
This follows NPSE 2.0 #359's ReadGeneral (`0xC31005..0xC31017`) and ObjectClass::Paradrop
(`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) from the
[author-linked release drive](https://zhytat.ysepan.com/). Parachuted bombs and their `IsBomb=`
branch remain outside the current descent implementation.

Per-building `AIPlanningCount=` repeats eligible base-plan candidates before seed selection
(`0x5056C1 → 0xC2C331`). The reader stores one byte; the native signed loop comparison repeats
counts 1–127, while zero and high-bit counts retain one entry. The existing planner and RNG
owners handle the resulting candidate vector.

Per-type `AIBuildLimit=` limits AI production using the existing tracked and produced-count
owners (`Factory_AI`, `0xC335A0..0xC33726`). Positive limits include limbo factory objects;
non-positive limits compare the magnitude against both counters, and zero blocks the type.
Reaching a cap clears the standing choice, without advancing the base plan. A capped building
can therefore stall construction.

NPSE's naval vehicle choice uses the existing mobile-choice owner. House Update asks the
land and naval channels in order (`0xC33AB0`), sharing the harvester decision and team
chooser. Suggest_New_Object reads the producer's channel (`0xC2F130`); exit, abandonment
and build-limit rejection clear the corresponding choice (`0xC33940`, `0xC33B50`,
`0xC33570`). These paths run when the game's data turns NPatch on (`rules::npatch_switch`).

The legacy `[General] EnableAIBuildLimitation=yes` switch applies the same comparison to
`BuildLimit=` (NPExt ext173 reader `0xC2D132`, gate `0xC2CF67`). It defaults to no. This is
compatibility with the [older NPExt release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/);
NPSE #359 replaced the global switch with `AIBuildLimit=`. If a VERA ruleset explicitly sets
both, both constraints apply before production starts. Clearing a choice does not skip an
unsatisfied building-plan node or guarantee the mobile chooser selects an uncapped type.

`[General] DisableParallelAIQueues=` defaults to no; its key turns NPatch on.
NPatch Extended (ext173) spells the same global switch
`DisableAIParallelProduction=` ("whether we should prevent AI factories from
'cloning' units"). ext173's `ReadGeneral` hook reaches the reader at
`0xC2BDDA..0xC2BDE7`, which writes `Rules+0x640`, immediately before
`EnableAIBuildLimitation` at `Rules+0x641`; `0xC2D482` gates the same five
counters. VERA reads the NPSE name first and falls through to the ext173 name
when it is absent or unparsable. The 2022-era revision that
[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) discusses sets the
name per type; only `[General]` is consulted here, so a type-section key stays
unread instead of driving this global switch. The NPSE native reader preserves
the current byte (`0xC30303..0xC3031A`); the Rules constructor zeroes it
(`0x66569B`). With yes, Factory_AI reserves one of five House
production counters before compatibility, allocation and construction (`0xC2F07C`):
aircraft, land vehicles, naval vehicles, infantry and buildings. Only vehicles split
by `Naval=`. The existing House AI production owner saves and hashes those counters.

Mobile exits release at their native class admission prefix, before later placement
can fail; buildings release after successful Unlimbo (`0xC33940`, `0xC2F184`,
`0xC2F1A3`). Abandonment releases the held object's House before refund (`0xC2EFB4`).
Failed starts and PointerExpired retain their reservation. Releases run independently
of the switch and clamp signed negative counts to zero, matching the original hooks.

## Bug-fix chains (NPExt changelog)

NPatch also carries the NPExt (NPatch Extended) bug-fix corrections this
implementation adopted: each chain fixes a defect the original game carries,
so with NPatch data on they are deliberate, documented deviations from native
behavior, not parity fixes. The inventory and its policy live in
[#3024](https://github.com/YuriPlanet/vera20k/issues/3024). Retail data turns
none of them on. Two unrelated corrections run in every build: a war factory
captured while letting a unit out still lets it out
([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)), and a
`Crashable=` transport such as the Night Hawk destroyed on the ground lets
its passengers out instead of killing them
([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)).
Each implemented fix records its issue, the NPExt changelog item it adopts,
and the native site the defect lives at, next to the Rust that changes it.
The sections follow the behavior chains of #3024.

### Rules and repeated INI reads

- #2928 (NPExt changelog item 5): a `[General]` pass that omits
  `PrismSupportModifier=` keeps the retained percentage exactly instead of
  multiplying it by another 100 (`ReadGeneral67114F`, scale at
  `0x0067116E`). An Ares build keeps Ares's own rescale
  (`RulesClass_Addition_General_PrismSupportModifier`, `0x1005D040`), which
  chops most values by one per keyless pass.
- #2929 (NPExt changelog item 88): a Rules pass that holds neither `Pip=`
  nor `OccupyPip=` keeps the retained frame. `ReadPip` (`0x004748A0`) derives
  its `ReadString32` default from the retained frame's slot in the adjacent
  name array (`0x0081B9B0`), so frame 3 re-read "red" and 11/12 re-read
  Ammo/Tiberium on every pass, drifting the pip. The Process owner decides
  the switch from the layer stack before the first pass
  (`NPatchInputs::fixes_from_layers`, the same owner `RuleSet::npatch_fixes`
  reads after projection) and hands it to the type processor; a held name
  still scans and an unknown name still returns 1. The first pass is
  unchanged.

### Superweapon and AI strategy

- #2933 (NPExt changelog item 86): the secret-lab startup assignment draws
  uniformly over the choices that remain, removes the granted one, and
  refills the whole list for further labs. Native
  `AssignSecretLabProduction68C050` (`68C112..68C1B5`) uses the drawn
  position against the original arrays — shrinking range, duplicate grants —
  and returns early when labs outnumber types, leaving every lab inert.
  NPExt's exact rewrite was not disassembled; this implements the corrected
  contract the report states. The draw ranges match native while labs do not
  outnumber types; each refilled lab adds one draw.
- #2935 (NPExt changelog item 9): the AI super-weapon rally pick
  (`AI_FindBestRallyTarget50CBF0`, choice `0x0050CF38..0x0050D16B`) skips a
  fully cloaked entry instead of letting its `RandomRanged(0, best + 10)`
  draw beat every real candidate.
- #2936 (NPExt changelog item 11): a pre-selected ChronoWarp click is
  refused, with no write, while its paired Sphere is held (IsSuspended, which
  `Update_Owned_Supers @ 0x0050AF10` sets on the IsPowered Sphere for low
  power or no online provider). Native `Fire_SW @ 0x004FAE50` launched the
  warp through ClickFire's PostClick exemption (`0x006CB933..0x006CB95F`),
  then cleared the Sphere's readiness and restarted its countdown while held
  (`0x004FAEA6..0x004FAEC1`).
- #2938 (NPExt changelog item 80): the Psychic Dominator strike's area
  damage books its kills to the Dominator's owner. Native passes the
  lightning-storm house slot (`0x00A9FACC`) — empty without an active
  storm — so building kills reached no score and no destroyed-buildings
  count.

### Combat target, order, fire and damage eligibility

- #2985 (NPExt changelog item 77): a submerged `LandTargeting=1` unit refuses
  a terrain object standing on land. Native T41 (`0x006FC7EB..0x006FC868`)
  reads the land type only for a Cell target; a tree is an Object target and
  its torpedo is `AG=yes`, so submarines and dolphins could force-attack shore
  trees.
- #2982 (NPExt changelog item 66): a garrison kill pays the shooter, not the
  next occupant in line. FireAt advances the building's fire index before its
  bullet kills (`0x006FF031..0x006FF085`), and Record_The_Kill's branch 4
  (`0x00702F98..0x00702FEA`) reads that post-advance slot, so a lone occupant
  could miss the award entirely. The shooter is the rotation slot one step
  back. Occupants leaving between shot and kill keep the recorded stale-slot
  residual.

- #2937 (NPExt changelog item 41): the passive acquisition scan
  (`TechnoClass::Greatest_Threat @ 0x006F8DF0`'s candidate gates) refuses an
  invulnerable candidate. Native gates G1..G13 have no invulnerability arm —
  the Iron Curtain is enforced receiver-side only — so auto-acquisition
  dumped fire into curtained units. The capture and occupy scans (masks
  `0x200`, `0x8000`, `0x10000`) keep native.
- #2942 (NPExt changelog item 7): a temporal erase pays one alliance-gated
  veterancy award. Native pays the Update's `VeterancyStruct::Add`
  (`0x0071A917..0x0071A978`, no alliance test) and Record_The_Kill's award
  (`0x00702D40`, zeroed for allies) together — friendly victims paid and
  enemy victims paid twice.
- #2945 (NPExt changelog item 54): a NULL `Assign_Target` (`0x006FCF5B`)
  mid-burst keeps the burst slot instead of resetting it, so the
  interrupted burst resumes and the full ROF still separates bursts — the
  cancellation no longer skips the reload.
- #2955 (NPExt changelog item 10): the guard hotkey's miner fallback
  (`Guard730D60`'s Unit slave-manager/Harvester arm) demands the issuing
  house's ownership. Native pairs that ownership-free arm with the MegaMission
  executor's owner-free retask (Queue `0x004C73B9`), so a foreign harvester
  caught in the selection could be stalled on area guard.
- #2961 (NPExt changelog item 72): the fire-error cell arm
  (`0x006FC7EB..0x006FC868`) reads only LandTargeting, so a `NavalTargeting=6`
  firer (dogs, Terror and Chaos Drones) could force-attack a water or beach
  cell. Under NPatch that firer type (`+0x600`) refuses the cell; every other
  firer is unchanged.
- #2968 (NPExt changelog item 65): HP exactly on `strength >> 1` counts as
  the yellow side, so the hit landing on it is the `DamageState::Yellow`
  crossing (yellow Tags 39/42, the damaged-building cue) and the next hit
  from it is no second crossing. Native `Object5F5390` answers Yellow only
  for `half <= previous && post < half`, so the exact boundary stayed
  Damaged and the `BuildingClass::ReceiveDamage @ 0x00442230` result table
  (`0x00442476`) never reached the global `BuildingDamageSound` request
  (`0x00442706`).
- #2963 (NPExt changelog item 4): a crash-latched aircraft (`Crashable` latch
  still held before impact) neither fires nor takes a new shot. Native T19
  (`0x006FC2D2`) tests only the falling byte `+0x8D`, and the Techno target
  gates T12..T18 (`0x006FC1B6`) have no crash arm, so a Rocketeer could fire
  while going down and be aimed at until impact. The passive acquisition scan
  already refuses `Health == 0` wrecks; this covers explicit and forced
  attack. `GameEntity::is_ai_alive` keeps its crash arm, so a Crashable wreck
  still updates until it lands.
- #2981 (NPExt changelog item 55): a kill's veterancy award divides by the
  recipient's OWN house cost factors. Native `Record_The_Kill`
  (`0x00702ED1..0x00702FD4`) prices every recipient arm through the victim's
  house, so industrial plants or country discounts on the victim's house
  skewed the killer's promotion speed.
- #2950 (NPExt changelog item 38): radiation does not re-kill an infantryman
  already at Health 0. Foot radiation (`0x004DA554..0x004DA635`) has no
  Health gate, and `TechnoClass::ReceiveDamage` reports Dead again at Health
  0 (`0x0070202E`), so a soldier dying to an `InfDeath=1/2` warhead inside a
  radiation field ran the death ladder a second time. Under NPatch the
  radiation step returns before its cell read.
- #2957 (NPExt changelog item 26): a parasite whose aircraft host dies in
  flight ejects at the host's air coordinate and crashes there. Native's
  `CanPlaceAtVictim` refuses an airborne victim (`0x0062AB52`) and
  `GetReleaseCoords` (`0x0062AC30`) snaps the eject to the ground cell under
  the kill, so a Terror Drone left an aircraft at ground level. Under NPatch
  the release keeps the victim's world coordinate, Z included, and the
  placed owner runs `FootClass::Crash` instead of standing orders; the Ares
  bomb-drop arm yields to it. Stock keeps the ground snap.
- #2952 (NPExt changelog item 92): an unforced attack click on a target the
  selected warhead cannot affect gets no Attack action. GetFireError tests
  Verses and mind control, not ReceiveDamage's `Radiation=`/
  `ImmuneToRadiation=` (`0x701BFE`), `PsychicDamage=`/
  `ImmuneToPsionicWeapons=` (`0x701C31`) or `Poison=`/`ImmuneToPoison=`
  (`0x701C64`) gates, so `shot_is_illegal` asks the receiver's type immunity
  through the shared `warhead_type_immunity` owner. The Psychedelic/
  ImmuneToPsionics pair stays out (the T26 check already refuses it), a
  forced order stays the override, and the Infiltrate/C4 arm keeps its
  building order. Stock is unchanged.
- #2947 (NPExt changelog item 44): a `Suicide=` weapon in a non-primary
  slot still runs the type's `DeathWeapon`. Native's death arm reads
  `CurrentWeaponNumber` (`+0x138`, the gunner's IFVMode or 0), so a modded
  `Explodes=no` type firing a secondary suicide weapon only self-destructed
  and left the target untouched. The self packet marks the firing as a
  suicide, and the arm treats the fired slot as numbered under the switch;
  the shot is not launched, so the Terrorist and the IFV passenger keep
  their native single blast. Stock is unchanged.
- #2944 (NPExt changelog item 14): a wave keeps FireAt's weapon index and
  its ongoing geometry re-reads that slot's `GetFLH`, not the hardcoded
  `GetFLH(0)` (`0x00762AF0`, `0x00762CA9`); the sonic cell damage
  (`WaveClass::DamageArea @ 0x0075F330`, `0x0075F395`) reads that slot's
  `AmbientDamage` and warhead; and the radiation beam's `SpawnRadBeam`
  anchor (`0x006FD620`) follows the firing slot. Retail reaches the FLH
  arm through `TELE`'s Secondary `MagneShake` and the FV's `Weapon10/11`;
  the sonic arm is dormant in retail data. Stock keeps the primary and the
  wave's index stays unset, so the stock state hash does not change.
- #2949 (NPExt changelog item 43): a Unit's `Burst=1` shot consumes a
  two-slot parity, so the FLH lateral mirror alternates the Aegis's missile
  launches; native's remainder wrapped the index to 0 and every shot left
  the same side. Only units take it — the DESO and SHK are infantry and keep
  the native slot — the stored index stays 0/1, and a multi-slot burst is
  unchanged.

### Weapon, wave and projectile source, path and range

- #2946 (NPExt changelog item 59): the GetROF early return for sonic
  weapons and live spark/fire/railgun systems (`0x006FCFE0..0x006FD036`)
  also takes the ROF-ability reduction (`0x006FD0E2..0x006FD14C`), so
  veteran and elite dolphins, squids and effect weapons keep their reload
  bonus.
- #2948 (NPExt changelog item 84): the InRange arming ceiling over
  structural bridges (`0x006F74D7..0x006F7504`) consults the projectile's
  `SubjectToCliffs=` — a projectile that ignores cliffs may shell a deck
  three or more levels up; cliff-respecting arcing shots stay refused.
- #2951 (NPExt changelog item 99): a missile whose aircraft target dies, or
  expires while it has a home pad and is not in the air, loses the target
  instead of taking the ground cell. Native's PointerExpired repair
  (`LoseTarget468430` / `PointerExpired468517` cell substitution) treats the
  low aircraft as ordinary, so anti-air fire that downs a landing aircraft
  flew into the airbase. The pad (Aircraft+0x6CC) stays set for the
  aircraft's life, so parked and departing aircraft take the arm too.
- #2986 (NPExt changelog item 85): the magnetic wave decays once its held
  target leaves its owner's weapon 0 `Range=`. Native's tracking decay
  (`WaveClass::Update_Wave @ 0x00762AF0`) skips type 3, so a magnetron beam
  followed its target at any distance. The other types' 2172-lepton bound
  would end beams inside the retail MagneticBeam's 12-cell range.

### Building placement, construction, economy and sensors

- #2930 (NPExt changelog item 53): the selected-building ring radius
  (`GetSensorRange @ 0x004566B0`) no longer consults `SensorArray=` — a
  `SensorArray=yes` building falls through to its normal weapon-range radius
  instead of drawing `CloakRadiusInCells=`. The cloak-generator arm keeps
  native behavior.
- #2953 (NPExt changelog item 17): a naval factory's rally accepts only a
  resolved water cell. Native `SetRallyPoint` (`0x00443860`) resolves the
  click in the Amphibious zone, so land tiles in that zone were accepted and
  beached the ships. A refused click still plays the rally announcement, and
  an opening shipyard whose offset cell is land gets no rally.
- #2965 (NPExt changelog item 6): a refused `UndeploysInto=` conversion
  (`BuildingClass::Mission_Selling @ 0x00449C30`, the Unlimbo refund tail
  `0x0044A16B..0x0044A176`) deletes the never-placed limbo Unit with the
  building. Native retains it, so its `Add_Tracking @ 0x004FF700` count kept
  feeding ShortGame's BaseUnit sum and the defeat gate
  (`HouseClass::Update` `0x004F8E92..0x004F8F77`) never declared the emptied
  house defeated. This is part of #2965: undeploying a yard already being
  sold is a separate VERA-versus-native gap.
- #2966 (NPExt changelog item 34): a `CanBeOccupied=` building refuses every
  entrant at or below red health, owner included
  (`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`, `IsRedHP` at `0x00457D8F`), so
  infantry released from a battle bunker their own house let drop to red could
  never re-garrison it. Under NPatch the building's own house is exempt;
  other houses keep the refusal.
- #2971 (NPExt changelog item 95): a tech building (`NeedsEngineer=`) owned
  by a MultiplayPassive house skips Grand_Opening's Idle18 + Active3..6 fill,
  and the capture's `Grand_Opening` re-run (`BuildingClass::ChangeOwner`,
  `0x00448CEF`) fills those empty slots once a non-passive house owns it.
  Native fills them at first opening (`0x0044632E..0x00446374`) with no
  ownership arm, so an un-owned oil derrick pumped from scenario placement.
  Placement for a real house keeps the native fill; a building handed back
  to a passive house keeps the slots it has.
- #2978 (NPExt changelog item 18): the prism supporter walk
  (`0x0044B357..0x0044B4BD`) refuses a tower in body state 0
  (Building+534), so unfinished towers no longer contribute beams during
  base build-up. A tower being sold is in the same state and is refused too.
- #2972 (NPExt changelog item 12): a player-built `SensorArray=` building
  stamps its `SensorsSight=` and `DetectDisguiseRange=` circles at opening
  despite the Construction mission, and limbo removes exactly that stamped
  deposit. Native `AddSensorArrayAt @ 0x00455820` refuses an effective
  Construction mission (the mission a built NAPSIS still holds), while its
  removal re-read the live owner and the signed `CloakRadiusInCells=` byte,
  leaving negative fringe counts and erasing the captor's coverage. The
  builder keeps its circle after a capture (native owner asymmetry, residual).
  Ares' counted sensor slot stays out of the path while this switch is on.
- #2960 (NPExt changelog item 71): an industrial plant does not discount an
  organic VehicleType (dolphin, squid). Native
  `TechnoTypeClass::Cost_Of` (0x00711F00) picks the UnitsCostBonus slot by
  RTTI and has no organic arm, so `FactoryPlant` multiplied them too; NPatch
  keeps the country's `Cost*Mult` and drops the plant factor.
- #2954 (NPExt changelog item 49): a war factory still being built
  (`Building+534` is 0) holds its finished vehicle instead of emitting it.
  Native `Factory_AI` gates only starting production, and the exit
  (`BuildingClass::Exit_Object @ 0x00443C60`) and the Strip `PLACE` tail had
  no construction admission, so the vehicle left the unfinished factory into
  its own footprint and stuck. The hold covers a `WeaponsFactory=` producer
  only; cloning vats, hospitals, armories, transports and reinforcement exits
  keep every native admission, and a manual `PLACE` keeps the finished object
  held for a later exit.

### Movement, crash, ejection, garrison and lifecycle

- #2934 (NPExt changelog item 4): the `MakeInfantry=` anim end
  (`AnimClass::AI @ 0x00423AC0`, refused-Unlimbo branch `0x00424B23`) frees
  the failed creation instead of leaving it in limbo. Natively a Genetic
  Mutator over an occupied cell allocated a fresh brute on every completed
  frame and never destroyed the refused one — unbounded object growth while
  the cell stayed blocked. The anim still steps its stage back and retries.
- #2956 (NPExt changelog item 19, parts 1–3): a unit the Magnetron lifts
  is not self-propelled — held locomotion plays no move sounds, flies on
  its ordinary `Speed=` instead of the type's higher `JumpjetSpeed=`, and a
  drop plays neither the crash voice nor the crashing sound. Native ran the
  victim's own foot move-sound tail over the held jumpjet route
  (`FootClass::AI @ 0x004DA530`), whose skip also drops that tail's Main RNG
  draw (`0x004DAACB`), copied the Jumpjet block at `0x54AD5C`, and raised
  the drop edge's crash latch (`0x004DEBD3..0x004DEC5F`). The changelog's
  held-aircraft death claim is wrong: native takes the Aircraft death
  explosion (`0x0041661F`), then `Crash` (`0x00416694`) and the Jumpjet
  drop (`0x0054AF33..0x0054AF60`), and VERA already falls that way.
- #2967 (NPExt changelog item 52): a manual garrison release with no ring
  exit is a no-op under NPatch instead of `KillOccupants(NULL)`
  (`SellBuilding @ 0x004580A9`, no-exit arm `0x00458180..0x00458190`), so a
  walled-in garrison no longer vanishes without a kill record.
- #2983 (NPExt changelog item 69): the water `DoAction` remap
  (`InfantryClass::Do_Action @ 0x0051D6F0`) maps Down to Tread like
  Walk/Stop, so Tanya or a SEAL ordered to lie down on water uses the
  tread pose instead of the native swim/standing inconsistency.

### Capture, mind control, lift and retaliation

- #2939 (NPExt changelog item 81): a C4 demolition, one fatal forced packet
  at the building's current health (`BuildingClass::Update`), still raises
  the owner's NotifyUnderAttack alarm before the death postlude. Native's
  non-fatal hit-response block never ran for that packet.
- #2977 (NPExt changelog item 42): an AI victim that already holds an attack
  target no longer overrides its mission for every accepted hit
  (`ShouldRetaliate`'s existing-target arm, `0x0070884A`). Native applied
  that arm only to a human house, so focus fire re-aimed any AI defender at
  the newest attacker. The battle-fortress/prism-tower charge loop the report
  describes is that same retarget; it has no separate runtime repro.
- #2943 (NPExt changelog item 13): a `BalloonHover=no` helicopter's crash
  takes the DeathWeapon arm, not only the `BalloonHover=yes` branch
  (`FootClass` crash end); a crashing helicopter now fires its death weapon
  whether it balloons or falls.
- #2959 (NPExt changelog item 58): when a squid's owner is defeated and the
  eater dies, the host's `ParalysisTimer` is cleared with the dropped
  `Parasite.Victim` link. Native only cleared the link
  (`0x004D998C..0x004D99A4`), leaving the ship paralyzed forever.
- #2962 (NPExt changelog item 74, parts 1 and 2): Stop on a lifting Magnetron
  releases the lift (`0x004C75F8` tail), and a wave that decays — on a target
  switch or at the end of its tracking — releases the victim it still holds.
  Native's IDLE event cleared only radio, destination and target, so the beam
  ended while the victim kept flying.
- #2973 (NPExt changelog item 30): capturing a building clears every other
  entity's attack target that still names it (`ChangeOwner` mission tail,
  `0x00448CEF`), and a C4 plant is refused when the target is already
  allied to the planter, so a Tanya or Boris cannot demolish the capture.
- #2974 (NPExt changelog item 62): a garrisoned psychic's control link
  follows the outermost transport hull instead of its stale stored
  position; the origin uses the `TechnoClass+0x11C` chain.
- #2975 (NPExt changelog item 63): selecting a battle fortress or transport
  exposes the control links of the psychics riding inside, through
  `CaptureManagerClass::DrawLinks`.
- #2976 (NPExt changelog item 64): a control ring whose owner is cloaked
  is not drawn until the owner decloaks; the anim and its state stay
  untouched.
- #2969 (NPExt changelog item 68): an engineer capture of a mind-controlled
  building dissolves the old controller's link. Native
  `TechnoClass::ChangeOwner` clears only the +2E0 original owner, so the
  `CaptureManager` node, +2C0 controller, ring and +2CC house controller
  survived and the building kept counting against the controller's limit.
  Under NPatch the ordinary structure transfer calls `FreeUnit` on the old
  controller first, then clears +2CC with the +2E0 write; a mind-control
  release keeps its own order.

### UI, presentation, audio and scenario lifetime

- #2931 (NPExt changelog item 79): scenario transitions clear the screen
  shake. Native's offset is the global Map's `+4`/`+8` (`0x0087F7E8`), which
  only decays while battle input runs (`0x004F4BB0`), so quitting mid-shake
  started the next game with leftover camera movement.
- #2932 (NPExt changelog items 82-83): a country's initial-veteran lists
  apply to every trainable category in the side bar, and a naval type never
  takes the spy-granted war-factory veteran flag (only its country's initial
  veterans).
- #2940 (NPExt changelog item 89): a bare Super weapon selection is
  cancelled by a control-group key or by the repair/sell toggles, mirroring
  the modes those Display setters already clear (`0x004AC660`, `0x004AC8C0`,
  `0x00731205`).
- #2941 (NPExt changelog item 95): a key release clears the held-key state
  even while the pause gate refuses the edge, so a held scroll key cannot
  keep the camera moving after a pause or focus loss.
- #2970 (NPExt changelog item 73): a building entering the Selling mission
  releases its gattling `Report=` loop immediately, instead of waiting for
  stage 2's limbo release (`0x006F6C6B`), so a sold Gatling cannon is silent.
- #2979 (NPExt changelog item 28): the action determination's warp rung also
  catches a still-warping-in actor over an entity target. Native limits the
  warp-in arm to Cell targets, so a pre-emergence chrono legionnaire fell
  through to the attack rung's pure weapon-range alternative and showed a
  force-attack cursor over friendlies. The rung answers every object target
  while warping in, enemies included.
- #2980 (NPExt changelog item 45): the T type-select seed set no longer grows
  the `DeploysInto`/`UndeploysInto` counterpart type
  (`TypeSelect__BuildSeedTypeIDs @ 0x00732D10`, Type+0x404/+0x408), so T with
  an MCV selected gathers MCVs only instead of also taking the Construction
  Yard, and vice versa. An Ares build follows `TypeSelectUseDeploy=`.
- #2984 (NPExt changelog item 70): the mind-control removal sound plays
  only for the two involved parties — the (former) controller and the
  owner the unit returns to. Native emitted a plain positional VocAt with
  no house filter, so every player heard it.
- #2964 (NPExt changelog item 15): a `Spawned=yes` Aircraft is not
  selectable. Stock `ObjectClass::CanBeSelected` (0x005F6C30) reads only
  `Selectable=`, and its `TechnoClass::IsControllable` (0x00700C40) refusal
  left the type selectable by a drag box; NPExt's ext173 hook
  (`0x5F6C5C -> 0xC2D1DB`, `WhatAmI==2`, `[type+0xD54]`) closes that. Only
  NPExt builds change; NPSE 2.0 keeps the original behavior.

## Original project and authors

VERA20K implements the documented behavior in Rust. It neither loads nor patches
`gamemd.exe`, and it does not redistribute NPatch binaries.

NPatch (NewPatch) is a RockPatch-based YR platform created by **CnCVK (VK)**,
a former RockPatch developer. The project has several editions:

- **NPatch 1.00** - the original release, published by CnCVK.
- **NPatch Extended (NPExt)** - released by **LH_Mouse** in January 2011 as an extension
  of NPatch SE/AE; its manual is NPExt #169 (2011), and it thanks pd and CnCVK. It is newer
  than the original NPatch but older than NPSE 2.0. VERA's legacy
  `EnableAIBuildLimitation` path cites the NPExt `ext173` reader
  (`0xC2D132`, gate `0xC2CF67`).
- **NPatch Special Edition (NPSE)** - installer #0020 on CnCVK's NPatch
  download page. The **NPSE 2.0 #359** manual and changelog are authored by
  **lydjjlyd**; its latest entry is dated 2026-07-07.
- **NPatch Autumn Edition (NPAE)** - installer #0011 on the same page.

The NPSE 2.0 manual credits its testers **我爱二次元**, **蓝天白云fd**,
**好人先昇**, **行少** and **凌敏SHOS**. That manual and its release are the
source for the `0xC3xxxx` addresses cited above.

简体中文：[扩展支持与原作者](../zh-CN/credits.md)。

## Cross-extension compatibility

Ares, Phobos and NPatch are orthogonal and mixable. Ares and NPatch are in every build and a
game's data switches them on ([Ares](ares.md), `rules::npatch_switch`), as it does the ported part
of Phobos; the rest of Phobos is not ported yet, so no build has it ([Phobos](phobos.md)).

Every implemented feature must keep working when Ares plays or the other capabilities are
compiled in. A chain
may depend on another **capability's own** state (for example a Phobos key that only a Phobos type
reads), but it must not assume the other features are absent, and it must not re-own state another
capability already owns. When two extensions touch the same native site, one of them wins by native
precedence and the other keeps its own owner — the Phobos radiation activation replacing the retail
one, with the retail substitution kept for builds that lack the capability, is the pattern to
follow.

There is one vocabulary for extra sides: the Ares per-Side section (`[Fourth]`, `[Fifth]`,
...). NPatch turns on that reader for sides 3 and later when Ares is off, but defines no
parallel `[General] Fourth*`, `[AI] FourthBaseDefenses=`, EVAMD `Fourth=` or `FourthLoad`
set. Ares and NPatch therefore cannot disagree field by field: both read the same key, and
the stock initialized value is the only fallback.

The build capability is recorded per combination: a save from one combination cannot load in
another, so a mixed build never reads a save written by a single-extension build. NPatch left
that matrix when it became a per-game switch: every build carries it, and a game with NPatch
keys differs from a stock game through its rules digest, not through the build stamp. A save
written by a build that still had the `npatch` feature names that capability and is refused by
the current build, which names the mismatch.
