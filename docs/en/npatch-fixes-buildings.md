# NPatch building and economy fixes

Part of the [NPExt bug-fix chains](npatch-features.md).

## Building placement, construction, economy and sensors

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
  to a passive house keeps the slots it has. Outside `NPatch=yes`, VERA keeps
  unengineered `NeedsEngineer=` buildings idle by default without skipping
  slot allocation via `[General] PauseUncapturedTechAnims=` (default `yes`,
  documented in [Ares building hooks](ares-building-house-hooks.md#buildings)).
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
