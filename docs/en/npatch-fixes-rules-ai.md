# NPatch rules and AI fixes

Part of the [NPExt bug-fix chains](npatch-features.md).

## Rules and repeated INI reads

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

## Superweapon and AI strategy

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
