---
layout: default
title: "Automatisches Feuer auf die eigene Position und Rachewaffen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Automatisches Feuer auf die eigene Position und Rachewaffen

Phobos ergänzt zwei TechnoType-Kampfhaken: Eine Einheit kann ohne Zielsuche
automatisch auf die eigene Position feuern, und eine getötete Einheit kann eine
Rachewaffe auf die direkte Tötungsquelle abfeuern. Beide wirken nur, solange
Phobos aktiv ist.

## Automatisches Feuer auf die eigene Position

```ini
[TechnoType]                       ; rulesmd.ini oder Typdaten der Karte
AutoTargetOwnPosition=yes          ; boolesch, Standard no (alt: AutoFire=)
AutoTargetOwnPosition.Self=yes     ; boolesch, Standard no (alt: AutoFire.TargetSelf=)
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `AutoTargetOwnPosition` | `false` | `Retaliate_And_Scan` zielt auf die eigene Zelle (Waffensuche für erzwungenes Feuer), statt zu scannen |
| `AutoTargetOwnPosition.Self` | `false` | Mit `AutoTargetOwnPosition` übergibt es das Objekt selbst (nicht seine Zelle) an `Assign_Target`; das native `Assign_Target` faltet ein Selbstziel auf die eigene Zelle |
| `AutoFire` | ungesetzt | Alter Alias, vor `AutoTargetOwnPosition` gelesen; der neue Schlüssel überschreibt ihn |
| `AutoFire.TargetSelf` | ungesetzt | Alter Alias, vor `AutoTargetOwnPosition.Self` gelesen; der neue Schlüssel überschreibt ihn |

Die Einheit muss weiterhin passiv Ziele erwerben dürfen: Mit
`CanPassiveAquire=no` erreicht sie diesen Scan nicht.

Der Phobos-Hook bei `0x7098B9` sitzt in
`TechnoClass::Retaliate_And_Scan @ 0x709820` nach dem Setzen des Scan-Timers.
Setzt der Typ `AutoTargetOwnPosition`, setzt der Hook das Ziel und kehrt nach
`0x7099B8` zurück, wobei die Prüfung eines gehaltenen passiven Ziels und
`Greatest_Threat` übersprungen werden. `Self=no` setzt die eigene Zelle als
Ziel (Waffensuche für erzwungenes Feuer); `Self=yes` übergibt das Objekt selbst
an `Assign_Target`, wie Phobos: Das native `TechnoClass::Assign_Target @
0x006FCDB0` faltet ein Selbstziel bei `0x006FCEB8` auf die eigene Zelle, sodass
beide Schlüssel bei gewöhnlichen Einheiten die eigene Zelle speichern (die
Zielsetter-Nebenwirkungen vor der Faltung laufen weiterhin). VERA20K führt den
vollständigen nativen `Assign_Target`-Pfad aus, statt diese Faltung zu
überspringen.

Konvertiert der Typ von `AutoTargetOwnPosition=yes` zu einem Typ ohne diesen
Schlüssel, wird das Ziel gelöscht, passend zu Phobos'
`FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:888-890`). Der parallele
Passivscan-Planer überlässt solche Akteure dem Live-Scan.

## Rachewaffen

```ini
[TechnoType]
RevengeWeapon=REVWEAPON            ; Waffeneintrag, Standard leer
RevengeWeapon.AffectsHouse=all     ; none|owner/self|allies/ally|team|enemies/enemy|all

[Warhead]
SuppressRevengeWeapons=no          ; boolesch, Standard no
SuppressRevengeWeapons.Types=      ; Waffeneintragsliste, Standard leer
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[TechnoType] RevengeWeapon` | leer | Waffe, die beim Tod auf den direkten Killer abgefeuert wird |
| `[TechnoType] RevengeWeapon.AffectsHouse` | `all` | Hausbeziehung zwischen Opfer und Killer, die den Schuss erlaubt |
| `[TechnoType] RevengeWeapon.AffectsHouses` | ungesetzt | Alter Alias, vor `RevengeWeapon.AffectsHouse` gelesen; der neue Schlüssel überschreibt ihn |
| `[Warhead] SuppressRevengeWeapons` | `false` | Ein tödlicher Treffer mit diesem Sprengkopf unterdrückt Rachewaffen |
| `[Warhead] SuppressRevengeWeapons.Types` | leer | Bei aktiver Unterdrückung nur diese Rachewaffen unterdrücken; leer unterdrückt alle |

Der Phobos-Hook bei `0x702672` läuft in `TechnoClass::ReceiveDamage` nach der
Todeswaffe (`0x70266D`) und vor der Bombenexplosion (`0x70267F`). Ein durch
einen direkten Treffer mit Quelle getötetes Opfer feuert seine `RevengeWeapon`
auf diesen Angreifer, mit dem Opfer als Invoker und dessen Haus als
Schusshaus. Gibt es keinen Angreifer (etwa unzugeordnete Flächenschäden oder
Superwaffen-Kills), wird kein Racheschuss abgefeuert. `AffectsHouse` wird
zwischen Opfer und Angreifer geprüft: `enemies` schießt auf einen feindlichen
Killer, `allies` oder `owner` nicht. Die eigene `RevengeWeapon` des Typs
feuert vor allen AttachEffect-`RevengeWeapon`-Schüssen.

Ein Killer-Sprengkopf mit `SuppressRevengeWeapons=yes` überspringt jede
Rachewaffe, wenn `.Types` leer ist, andernfalls nur die genannten Waffen
(Groß-/Kleinschreibung egal). `.Types` wirkt nicht, solange
`SuppressRevengeWeapons=no` gilt. Dieselbe Unterdrückung gilt auch für
AttachEffect-Rachewaffen.

## Zuständigkeit in VERA20K

- `rules/native_processing/processed_type.rs`, `rules/object_type.rs`,
  `rules/object_type/reader.rs`, `rules/object_type/queries.rs`: die
  TechnoType-Schlüssel, Alias-Lesen im Phobos-Regeldurchlauf und Projektion.
- `rules/warhead_type.rs`: `SuppressRevengeWeapons` und `.Types`-Filter.
- `sim/world/techno_ai/target_scan.rs` und `scan_batch.rs`: der
  Auto-Ziel-Zweig in `retaliate_and_scan` (`Self` übergibt das Objekt selbst an
  das bestehende `Assign_Target`, das die native Faltung ausführt) und der
  Live-Scan-Ausschluss in `plan_passive_scan` und im unabhängigen Scanner.
- `sim/combat/receiver_death.rs` und `sim/attach_effect/combat.rs`: die
  Rachewaffenverteilung nach dem Tod, Sprengkopf-Unterdrückung und
  AttachEffect-Integration.
- `sim/game_entity/type_conversion.rs`: Ziel löschen, wenn eine Konvertierung
  `AutoTargetOwnPosition=` verliert.
- `rules/ruleset/config_hash/later_parts.rs` und
  `sim/snapshot/migration/history.rs`: Regeldigest-Teil für Mehrspieler und
  Speicherlayout-Migration für die neuen Typreferenzen.