# NPatch movement and control fixes

Part of the [NPExt bug-fix chains](npatch-features.md).

## Movement, crash, ejection, garrison and lifecycle

- #2934 (NPExt changelog item 4): the `MakeInfantry=` anim end
  (`AnimClass::AI @ 0x00423AC0`, refused-Unlimbo branch `0x00424B23`) frees
  the failed creation instead of leaving it in limbo. Natively a Genetic
  Mutator over an occupied cell allocated a fresh brute on every completed
  frame and never destroyed the refused one — unbounded object growth while
  the cell stayed blocked. The anim still steps its stage back and retries.
  VERA plays this fix in every game but an Ares one (which ends the anim
  instead), with NPatch or without, YR or RA2 Mode. The failed brute's stable
  ID and constructor draw stay spent as natively; only the leaked object goes,
  with its planning token and its place in its house's tracked counts. The
  leak reached play in three ways, which the fix removes: the growing count
  (the owner's infantry total could pass the squad crate's limit of 100 or
  keep trigger event 56 from firing), the owner's Blowup_All (defeat,
  Flag_To_Die or trigger action 119), which also killed every leaked brute,
  and a Wasm module's poll bound to the brute's type, which counted them.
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
- #2958 (NPExt changelog item 29): a `Crashable=` transport such as the
  Night Hawk destroyed on the ground lets its passengers out like any other
  transport. Natively `UnitClass::ReceiveDamage` stops every `Crashable=`
  type's passenger escape (`0x00737FB0`) and leaves them to its Crash, which
  refuses a unit on the ground (`0x004DEBB6`), so its UnInit kills the cargo
  with no kill credit (`KillPassengers(NULL)`, `0x005F660D`). An airborne
  one still crashes with them. [Fix Original Gameplay
  Bugs](original-bug-fixes.md) plays it too.
- #2967 (NPExt changelog item 52): a manual garrison release with no ring
  exit is a no-op under NPatch instead of `KillOccupants(NULL)`
  (`SellBuilding @ 0x004580A9`, no-exit arm `0x00458180..0x00458190`), so a
  walled-in garrison no longer vanishes without a kill record.
- #2983 (NPExt changelog item 69): the water `DoAction` remap
  (`InfantryClass::Do_Action @ 0x0051D6F0`) maps Down to Tread like
  Walk/Stop, so Tanya or a SEAL ordered to lie down on water uses the
  tread pose instead of the native swim/standing inconsistency.

## Capture, mind control, lift and retaliation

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
