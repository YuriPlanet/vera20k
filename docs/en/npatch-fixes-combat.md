# NPatch combat and weapon fixes

Part of the [NPExt bug-fix chains](npatch-features.md).

## Combat target, order, fire and damage eligibility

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
  two-slot parity, so the FLH lateral mirror alternates launch sides;
  native's remainder wrapped the index to 0 and every shot left the same side.
  Only units take it — the DESO and SHK are infantry and keep the native slot
  — the stored index stays 0/1, and a multi-slot burst is unchanged. VERA also
  alternates launch sides for any `Burst=1` Unit weapon with a non-zero
  lateral FLH under [Fix Original Gameplay Bugs](original-bug-fixes.md), or
  where `[General] AlternateSingleBurstUnitSides=yes`; an explicit `=no`
  keeps stock `gamemd.exe` behavior even under that box (not under
  `NPatch=yes`).

## Weapon, wave and projectile source, path and range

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
