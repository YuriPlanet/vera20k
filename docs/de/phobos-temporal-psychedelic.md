---
layout: default
title: "Phobos Temporal-Schaden und Psychedelic-Stapelung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Temporal-Schaden und Psychedelic-Stapelung

Jeder VERA20K-Build enthält diese Phobos-Funktionen. Ein Schlüssel unten oder
`[General] Phobos=yes` schaltet den Phobos-Schalter des Spiels ein. Bei
ausgeschaltetem Schalter behält Temporal den originalen Kettenrohschaden und
Psychedelic überschreibt den Timer.

```ini
[General]                                  ; rulesmd.ini
Phobos=yes                                 ; optionaler Schalter

[CombatDamage]                             ; globale Standardwerte
Temporal.ApplyVersus=no                    ; Standard no
Temporal.ApplyMultiplier=no                ; Standard no
Psychedelic.StackingMode=override          ; Standard override

[SOMEWARHEAD]                              ; ein [Warheads]-Eintrag
Temporal.ApplyVersus=                      ; nullbares Bool; unset erbt global
Temporal.ApplyMultiplier=                  ; nullbares Bool; unset erbt global
Damage.Deployed=1.0                        ; Phobos Valueable<double>, Standard 1.0
Psychedelic=yes
Psychedelic.StackingMode=                  ; nullbares Enum; unset erbt global
```

## Temporal-Sprengkopfschaden

Das Original-`TemporalClass::Update` (`0x0071A84E`) addiert den Rohschaden der
Kopfwaffe und ruft `SumChainDamage` (`0x0071AB10`) mit Tiefe 1 auf den ersten
Hilfskettenknoten auf. Phobos ersetzt `0x0071AB10` durch eine Schleife
(Funktionssprung an dieser Adresse), die höchstens 50 Hilfsknoten bearbeitet;
der Rohschaden der Kopfwaffe bleibt unverändert. Jeder Hilfsknoten nutzt seine
eigene Waffe und sein Ziel:

- `Temporal.ApplyMultiplier`: multipliziert den Warp-Schaden mit dem aktuellen
  Feuerkraft-Multiplikator des Hilfsknotens und teilt ihn anschließend durch
  den aktuellen Panzerungsmultiplikator des Ziels (Einheit/Land/AE/Rang,
  einschließlich Phobos-AttachEffect-Panzerungschancen). Der Panzerungshelfer
  läuft mit `realHit=false`, sodass weder HitAnim noch Timerstart hinzukommen.
- `Temporal.ApplyVersus`: schickt den Warp-Schaden bei Distanz 0 und dem
  `Verses`-Eintrag der Zielpanzerung durch `MapClass::GetTotalDamage`
  (`0x00489180`). Bei Infanteriezielen wird stationierte Infanterie zusätzlich
  mit Phobos' `Damage.Deployed` multipliziert (lokale `Valueable<double>`-Kopie
  des Ares-Schlüssels, Standard 1.0), sonst multipliziert liegende Infanterie
  mit dem Original-`ProneDamage`.
- Ein Sprengkopf-`Temporal.ApplyVersus` / `Temporal.ApplyMultiplier` überschreibt
  den globalen Wert; `<default>`, `none` und `<none>` löschen ihn und stellen
  die Vererbung wieder her. `Temporal.ApplyVersus` führt den mit Feuerkraft
  skalierten Wert durch den Kernel und multipliziert das Kernel-Ergebnis in der
  Phobos-Reihenfolge mit dem Panzerungskehrwert und dem
  `ProneDamage`/`Damage.Deployed`-Faktor; jeder Ganzzahlschritt kürzt per `ftol`.

## Distanz des Temporal-Strahls in offenen Transportfahrzeugen

In einer Kampffestung misst der Strahl eines Chrono-Legionärs bei
eingeschaltetem Phobos die Entfernung zum Ziel mit
`ObjectClass::DistanceFrom` (`0x005F6440`). Das Original
`TemporalClass::Update` (`0x0071A79D..0x0071A846`) nutzt die 3D-Distanz der
beiden `GetCoords`-Punkte und lässt den Strahl jenseits von
`OpenToppedWarpDistance=` Zellen los. Phobos
`src/Misc/Hooks.BugFixes.cpp` (`DEFINE_HOOK(0x71A7BC,
TemporalClass_Update_DistCheck, 0x6)`, Rückkehr nach `0x71A82C`) ersetzt
diese Distanz durch `pThis->Owner->DistanceFrom(pTarget)`: Die Höhe zählt
nicht, und bei einem Gebäudeziel wird die Fundamentgröße
`(width + height) * 64` Leptons abgezogen, mindestens 0. Ohne Phobos bleibt
die Originalprüfung; Chrono-Legionäre zu Fuß nehmen diesen Pfad nie.

## Psychedelic-Stapelung

Phobos' `0x701D6B`-Hook ersetzt den Original-Schreibbefehl
`BerzerkDurationLeft = damage`. Der Modus kombiniert den alten Timer und den
neuen Schadenswert (in Kernel-Ganzzahleinheiten):

| `Psychedelic.StackingMode` | Ergebnis |
|---|---|
| `override` | neuer Wert (Standard; Originalverhalten) |
| `setifzero` | neuer Wert nur bei altem Timer 0 |
| `min` | kürzerer von alt und neu, mindestens 0 |
| `max` | längerer von alt und neu |
| `add` | alt + neu (sättigend) |
| `subtract` | alt - neu, mindestens 0 (sättigend) |
| `multiply` | alt * neu, begrenzt auf 0..i32::MAX |
| `divide` | alt / neu; neu 0 lässt den alten Timer unverändert |

Der Sprengkopfschlüssel überschreibt den globalen Wert und wirkt nur bei
`Psychedelic=yes`. Wie in Phobos schreibt ein Ergebnis von 0 oder weniger den
Timer, überspringt aber den Aktivierungsanhang (`0x701D71..0x701DBA`): kein
Teamentfernen, Ziel löschen oder Hunt-Einreihen. Ist Berserk bereits aktiv und
der neue Timer nicht positiv, bleibt das Aktiv-Flag gesetzt, entsprechend dem
Originalzweig, der bei gesetztem Aktiv-Flag zurückkehrt.

## Native Stellen

- gamemd `TemporalClass::Update` `0x0071A84E..0x0071A88A` und
  `TemporalClass::SumChainDamage` `0x0071AB10..0x0071AC30` (Rekursion endet bei
  Tiefe 50). Phobos `src/Ext/Techno/Hooks.cpp:2298-2379` ersetzt `0x71AB10` per
  `DEFINE_FUNCTION_JUMP(LJMP, 0x71AB10, ...)`; Panzerung und Feuerkraft der
  Hilfsknoten kommen aus `src/Ext/Techno/Body.cpp`, die globalen
  Temporal-Schlüssel werden in `src/Ext/Rules/Body.cpp:591-592` gelesen, die
  Sprengkopfschlüssel in `src/Ext/WarheadType/Body.cpp:212-213` und
  `Damage.Deployed` in `src/Ext/WarheadType/Body.cpp:525`.
- gamemd `TemporalClass::Update` `0x0071A79D..0x0071A846` prüft die
  Warp-Distanz für offene Transportfahrzeuge über die 3D-`GetCoords`-Distanz.
  Phobos `src/Misc/Hooks.BugFixes.cpp` (`DEFINE_HOOK(0x71A7BC,
  TemporalClass_Update_DistCheck, 0x6)`, Rückkehr nach `0x71A82C`) ersetzt sie
  durch `pThis->Owner->DistanceFrom(pTarget)` (`0x005F6440`).
- gamemd Psychedelic-Zweig `0x00701D64..0x00701DBA`: `0x701D64` ruft
  `MapClass::GetTotalDamage` (`0x489180`), `0x701D69` speichert den Schaden,
  `0x701D6B` schreibt `BerzerkDurationLeft`, `0x701D71` prüft das Aktiv-Flag.
  Phobos `src/Ext/WarheadType/Hooks.cpp:692-711`
  (`DEFINE_HOOK(0x701D6B, TechnoClass_ReceiveDamage_Psychedelic, 0x6)`) besitzt
  die Stapelberechnung.
- `src/Utilities/EnumFunctions.cpp:119-158` und `src/Utilities/Enum.h:265`
  definieren Enum und Arithmetik; Phobos liest `Psychedelic.StackingMode` in
  `src/Ext/WarheadType/Body.cpp:474` und `src/Ext/Rules/Body.cpp:559`.

## Zuständigkeit in VERA20K

- `rules/phobos_psychedelic.rs`: Parser und Arithmetik der Stapelmodi.
- `rules/combat_damage.rs`, `rules/warhead_type.rs`,
  `rules/phobos_switch.rs`: neue Schlüssel, globale Standards, nullbare
  Sprengkopfliesten und isoliertes Lesen des geteilten `Damage.Deployed`.
- `rules/ruleset/config_hash.rs`: Phobos-eigener Digest-Block für
  nicht-standardmäßige Temporal/Psychedelic-Einstellungen; Original- und
  Phobos-aus-Spiele behalten ihren alten Digest.
- `sim/temporal.rs`: Phobos-Hilfsketten-Hook, unter `rules.phobos()` die
  Distanz des Strahls in offenen Transportfahrzeugen (über
  `sim/combat/attack_target.rs::object_distance_to`), Feuerkraft/Panzerung der
  Hilfsknoten sowie Verses/ProneDamage/Damage.Deployed; der Originalzweig bleibt
  unverändert. `sim/attach_effect/combat.rs` ergänzt das `realHit`-Flag,
  `sim/combat/receiver_call.rs` teilt `current_armor_multiplier`.
- `sim/combat/state.rs`, `sim/combat/receiver_health.rs` und
  `sim/combat/world_receiver.rs`: Stapelübergang, Timer-Schreiben und der
  bedingte Berserk-Aktivierungs-/Ziel-/Hunt-Anhang.