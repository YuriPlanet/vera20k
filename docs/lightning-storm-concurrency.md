# Concurrent Lightning Storms

The retail game keeps one set of Lightning Storm globals (`0x00A9FAB4` and
neighbours): a storm that rages or counts down refuses every other launch,
whoever owns it (`LightningStorm::HasDeferment @ 0x0053A0E0`, checked by
`SuperClass::ClickFire`). VERA can raise that limit from a mod or a map's data.
The original stays the default: without the key, the game plays as gamemd does.

```ini
; A mod's RULESMD.INI, or a map
[General]
LightningStormMaxConcurrent=3   ; 1 is the retail game; clamped to 1..=20
[LightningStormSpecial]         ; unchanged: one superweapon, many storms
Type=LightningStorm
```

- The cap counts storms that rage or count down. A storm's duration, start
  frame, cell, house and clouds are its own; a new storm starts on the first
  free instance, in creation order. Lighting is shared: any raging storm takes
  the Ion profile, and the Ares `Light.*` of the first storm with one applies.
  Each storm starts its own radar outage for every house it does not count an
  ally.
- A launch past the cap is refused as the retail one always is: no charge, no
  cooldown, the owner's client prints the "storm active" line.
- Computer players fire while the count is below the cap. Ares's
  `lightningstorm_inactive` target warning means "the cap is reached".
- `Stop` (trigger action 45 and the team script) ends every raging storm.
- Trigger actions 44 and 102 keep the retail guard: they start nothing while a
  storm rages, and a countdown does not admit them.

Residuals: the trigger guard above is not raised to the cap yet; an Ares game's
trigger storm still attaches to the current Ares storm rather than reserving a
new instance; a per-type cap is not read. The extra instances are a new saved
field, so this writer's layout (`0xECCECCCB`) differs from the previous
writer's; the audited migration row (`sim::snapshot::migration`) and the frozen
`main-c2ab1b6f7` fixture convert an older save with one storm, and its rules
re-read the cap as before. See `docs/save-compatibility.md`.

Code: `sim::superweapon::lightning_storm` (`LightningStorm::more`, `reserve_slot`,
`process_one`) and the cap read in `rules::ruleset::general`
(`LightningStormMaxConcurrent`, default 1, clamped to `1..=20`).
