# Bedrohungslose Gebäude automatisch angreifen

`[General] AutoTarget.NoThreatBuildings=` (Standard `no`) und
`[General] AutoTargetAI.NoThreatBuildings=` (Standard `yes`) legen fest, ob
ein menschlicher bzw. Computer-Scanner ein unbewaffnetes oder bedrohungsloses
feindliches Gebäude automatisch anvisieren darf.
`[Weapon] AttackNoThreatBuildings=` überschreibt beide: `yes` lässt das
Gebäude zu, `no` lehnt es ab, ungesetzt fällt auf den globalen Schlüssel des
Scanners zurück.

```ini
[General]
AutoTarget.NoThreatBuildings=yes
AutoTargetAI.NoThreatBuildings=yes

[SomeWeapon]
AttackNoThreatBuildings=yes
```

Gelesen wird in Phobos `Ext/Rules/Body.cpp:517-518`
(`Ext/Rules/Body.h:931-932`) und `Ext/WeaponType/Body.cpp:206`
(`Nullable<bool>`). Bei `0x6F85CF` (`Ext/Techno/Hooks.cpp:1848-1858`)
überspringt ein zugelassenes Gebäude die gesamte menschliche
Gebäude-Ablehnung `0x6F85AB..0x6F8601` bis zum Annahme-Ende `0x006F8604`,
auch wenn es gerade keine Waffe hat. Mit ausgeschaltetem Phobos bleibt die
ursprüngliche Ablehnung erhalten.

## Zuständigkeit in VERA20K

- `rules::phobos_globals::PhobosGlobals::{auto_target_no_threat_buildings,
  auto_target_ai_no_threat_buildings}` aus `[General]`.
- `rules::weapon_type::WeaponType::phobos_attack_no_threat_buildings` löst die
  Waffen-Überschreibung gegen das Mensch/KI-Paar auf und ist mit
  ausgeschaltetem Phobos immer `false`.
- `sim::combat::greatest_threat::admit_candidate` wertet das Tor mit der
  gewählten Waffe (ohne Waffe mit dem globalen Paar) aus;
  `admit_target_policy_and_layer_gates` überspringt dann G24.
- Bei aktivem Phobos und von den Defaults abweichenden Werten gehen die
  Schlüssel über `phobos-no-threat-buildings-v1` in den Regeln-Digest ein.
