# Auto-targeting non-threatening buildings

`[General] AutoTarget.NoThreatBuildings=` (default `no`) and
`[General] AutoTargetAI.NoThreatBuildings=` (default `yes`) decide whether a
human or computer scanner may auto-target an enemy building that is unarmed or
poses no threat. `[Weapon] AttackNoThreatBuildings=` overrides both: `yes`
admits the building, `no` refuses it, and an unset value falls back to the
scanner's global key.

```ini
[General]
AutoTarget.NoThreatBuildings=yes
AutoTargetAI.NoThreatBuildings=yes

[SomeWeapon]
AttackNoThreatBuildings=yes
```

The keys are Phobos `Ext/Rules/Body.cpp:517-518` (`Ext/Rules/Body.h:931-932`)
and `Ext/WeaponType/Body.cpp:206` (`Nullable<bool>`). At `0x6F85CF`
(`Ext/Techno/Hooks.cpp:1848-1858`) an admitted building skips the whole human
building reject at `0x6F85AB..0x6F8601` and reaches the accept tail at
`0x006F8604`, even when the building currently has no weapon. With the Phobos
switch off the stock reject is unchanged.

## Where VERA20K owns it

- `rules::phobos_globals::PhobosGlobals::{auto_target_no_threat_buildings,
  auto_target_ai_no_threat_buildings}` read from `[General]`.
- `rules::weapon_type::WeaponType::phobos_attack_no_threat_buildings` resolves
  the per-weapon override against the human/AI pair; it is always `false` with
  Phobos off.
- `sim::combat::greatest_threat::admit_candidate` resolves the gate with the
  selected weapon (or the global pair when no weapon is selected) and
  `admit_target_policy_and_layer_gates` skips G24's human building reject when
  admitted.
- The keys enter the rules digest through `phobos-no-threat-buildings-v1`
  when Phobos plays and a value differs from its default.
