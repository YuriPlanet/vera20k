---
layout: default
title: "Phobos-Trümmeranimationen und -grenzen für Sprengköpfe"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Trümmeranimationen und -grenzen für Sprengköpfe

Jeder VERA20K-Build enthält diese Phobos-Funktion. Ein Phobos-Schlüssel an
einem Sprengkopf oder `[General] Debris.Conventional=` sowie
`[General] Phobos=yes` schaltet den Phobos-Schalter des Spiels ein. Bei
ausgeschaltetem Schalter bleibt der Trümmerblock der Detonation der
Originalblock von gamemd und die neuen Schlüssel werden ignoriert.

```ini
[General]                          ; rulesmd.ini
Debris.Conventional=false          ; boolean, default no

[SOMEWARHEAD]                      ; a [Warheads] entry
DebrisAnims=                       ; AnimType-Liste; fehlend/leer/<default> behält [General] MetallicDebris
Debris.Conventional=               ; nullbarer Boolean, Standard [General]
DebrisTypes.Limit=                 ; nullbarer Boolean; Standard yes, wenn min(DebrisTypes, DebrisMaximums) > 1
DebrisMinimums=                    ; Ganzzahlliste, gepaart mit DebrisTypes / DebrisMaximums
```

`DebrisAnims` ist eine nullbare Phobos-Typenliste: ein fehlender oder leerer
Wert oder das Literal `<default>` fällt auf `[General] MetallicDebris=`
zurück. Jeder andere Wert ersetzt diese Liste für den Animationszweig des
Sprengkopfs. Einträge, die keine Animation aus `[Animations]` nennen, werden
verworfen; eine Liste, die zu nichts aufgelöst wird, erzeugt kein Stück und
zieht keine RNG für die Stückauswahl. Die aufgelöste Animation erhält über
Phobos' `SetAnimOwnerHouseKind`-Aufruf das Schusshaus: `CreateUnit.Owner` und
`MakeInfantryOwner` folgen ihren üblichen Selektoren, fallen auf den
Schützenbesitzer zurück und wenden die Haus-Remap an, wenn der Animationstyp
remappbar und das Haus nicht besiegt ist.

`Debris.Conventional` überspringt, wenn es am Sprengkopf oder in `[General]`
yes ist, den gesamten Trümmerblock – einschließlich der
`MinDebris..=MaxDebris`-Zuteilung – wenn die Zelle des Geschosses
`LandType=Water` hat. Der Sprengkopfschlüssel überschreibt den globalen Wert.
Ein nichtpositives `MaxDebris` überspringt weiterhin zuerst, wie in gamemd.

Mit eingeschaltetem Phobos folgt der Block Phobos' `DebrisTypes`-Verteilung:

- Die Eintragszahl ist `count = min(DebrisTypes.Count, DebrisMaximums.Count)`.
  Eine nichtleere `DebrisTypes` ohne `DebrisMaximums` nimmt daher den
  Animationszweig, während das Original nur `DebrisTypes.Count` prüft.
- Bei `count > 0` zieht jeder Eintrag eine Anzahl zwischen Minimum und
  Maximum und erzeugt so viele VoxelAnim-Trümmer. Das Maximum wird auf
  mindestens 1 angehoben; das Minimum wird auf mindestens 0 geklemmt und
  stammt aus `DebrisMinimums`. Eine kürzere `DebrisMinimums`-Liste
  wiederholt ihren letzten Eintrag; eine leere Liste verwendet 0. Jeder Zug
  wird auf das verbleibende Budget begrenzt. `DebrisTypes.Limit=yes` (Standard
  bei `count > 1`, sonst no) stoppt nach einem Durchlauf, lässt Restbudget
  unverbraucht und fällt nie auf den Animationszweig zurück; `no` beginnt
  wieder bei Eintrag 0, bis das Budget verbraucht ist.
- Bei `count <= 0` läuft der Animationszweig einmal pro Budgetpunkt, zieht
  `RandomRanged(0, Listenlänge - 1)` aus `DebrisAnims` (oder dem globalen
  `MetallicDebris`-Rückfall) und erzeugt die Animation an der
  Geschosskoordinate mit dem oben beschriebenen Besitzer.

Der Phobos-Poolzug ist `RandomRanged(MinDebris, MaxDebris)` auf dem
Szenario-RNG, einschließlich der Obergrenze; das Original zieht
`MinDebris..=(MaxDebris - 1)`.

## Native Stellen

- gamemd `BulletClass::DetonateAtCoord` (`0x004690B0`): der Trümmerblock bei
  `0x00469D0C..0x00469EBA`; `0x00469D12` prüft `MaxDebris <= 0` und springt vor
  dem Phobos-Hook nach `0x00469EBA`. Das Originalbudget zieht den oberen Wert
  auf `MaxDebris - 1` herab.
- Phobos `Hooks.DetonateLogics.cpp:218-296` (`DEFINE_HOOK(0x469D1A,
  BulletClass_Logics_Debris, 0x6)`, `SkipGameCode=0x469EBA`) besitzt den
  Wasser-Skip, den Poolzug, die Typen-Schleife mit Limit/Minima und den
  `DebrisAnims`/`MetallicDebris`-Animationszweig.
- Phobos `src/Ext/WarheadType/Body.cpp:327-330` liest `DebrisAnims`,
  `Debris.Conventional`, `DebrisTypes.Limit` und `DebrisMinimums`;
  `src/Ext/Rules/Body.cpp:501` liest `[General] Debris.Conventional`.
- Phobos `src/Ext/Anim/Body.cpp:108-146` (`SetAnimOwnerHouseKind`) wählt
  Animationsbesitzer und Remap; `src/Utilities/Template.h:351-375` liefert die
  `<default>`/Leeranalyse der nullbaren Liste.

## Zuständigkeit in VERA20K

- `rules/warhead_type.rs`: die nullbaren Schlüssel pro Sprengkopf und
  `DebrisMinimums`, gelesen hinter dem Phobos-Schalter.
- `rules/ruleset/general.rs`: `[General] Debris.Conventional`.
- `rules/ruleset/country_side.rs`: `RuleSet::debris_conventional_for`.
- `rules/ruleset/config_hash.rs`: der Phobos-eigene Digest-Block für die neuen
  Einstellungen; Original- und Phobos-aus-Spiele behalten ihren alten Digest.
- `sim/combat/world_receiver.rs`: `emit_warhead_debris` besitzt Wasserprüfung,
  Budgetzug, Verteilung und Besitzerübergabe.
- `sim/voxel_anim.rs`: `debris_budget_phobos`, `throw_typed_debris_phobos`,
  `typed_debris_count` und `ShpDebrisSource::WarheadDebrisAnims`.
- `sim/combat/destruction_effects.rs`:
  `DeathAnimFollowUp::SetAnimOwnerHouseKind` wendet den
  Phobos-Besitzer/Remap-Aufruf nach der Aufnahme der Animation an.
- `sim/combat/phobos_warhead_debris_tests.rs`: Produktions-Detonationstests
  für Animationszweig, Wasserprüfung, Typenlimit/-minima und
  Originalkompatibilität.