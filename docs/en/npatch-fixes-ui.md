# NPatch UI and scenario fixes

Part of the [NPExt bug-fix chains](npatch-features.md).

## UI, presentation, audio and scenario lifetime

- #2931 (NPExt changelog item 79): scenario transitions clear the screen
  shake. Native's offset is the global Map's `+4`/`+8` (`0x0087F7E8`), which
  only decays while battle input runs (`0x004F4BB0`), so quitting mid-shake
  started the next game with leftover camera movement. Enabled by default in
  VERA via `[General] ResetScenarioScreenShake=` (default `yes`, set `no` for
  stock behavior when `NPatch=yes` is off).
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
  keep the camera moving after a pause or focus loss. Enabled by default in
  VERA via `[General] ClearHeldScrollKeysOnPause=` (default `yes`, set `no`
  for stock behavior when `NPatch=yes` is off).
- #2970 (NPExt changelog item 73): a building entering the Selling mission
  releases its gattling `Report=` loop immediately, instead of waiting for
  stage 2's limbo release (`0x006F6C6B`), so a sold Gatling cannon is silent.
  Enabled by default in VERA via `[General] StopSoldGattlingSound=` (default
  `yes`, set `no` for stock behavior when `NPatch=yes` is off).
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
  NPExt builds change; NPSE 2.0 keeps the original behavior. Enabled by
  default in VERA via `[General] UnselectableSpawnedAircraft=` (default
  `yes`, set `no` for stock behavior when `NPatch=yes` is off).
