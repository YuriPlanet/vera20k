---
layout: default
title: "Optionale Phobos-Zielsuch- und Wachreichweiten"
lang: de
---

# Phobos-Zielsuch- und Wachreichweiten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Zwei optionale `[TechnoType]`-Schlüssel ändern, wie weit eine Einheit nach Zielen sucht. `AreaGuardRange=` ersetzt das ausdrückliche `GuardRange=` des Typs, solange die Einheit den Auftrag „Area Guard“ ausführt, und `MaxGuardRange=` begrenzt die Reichweite, nachdem das Original sie verdoppelt hat. Beide sind in jedem Build enthalten: Ein Spiel, dessen Regeln, Modus oder Karte einen der Schlüssel enthält, schaltet Phobos für dieses Spiel ein ([der Phobos-Schalter](phobos.md#the-phobos-switch)).

```ini
[TechnoType]
MaxGuardRange=16  ; Gleitkommazahl, Entfernung in Zellen, Standard 16
AreaGuardRange=   ; Gleitkommazahl, Entfernung in Zellen; nicht gesetzt behält GuardRange
```

`GuardRange=` bleibt der ursprüngliche Schlüssel. Fehlt er oder ist er null, greift das Original auf die größere Reichweite der Slots 0 und 1 zurück. Mit Phobos nimmt dessen Ersatzimplementierung stattdessen für einen Nicht-Gattling-Typ mit `TurretCount>0` `GetWeaponRange(CurrentWeaponNumber)`, also den Turm, der gerade feuert; ein Spiel ohne Phobos behält die native Form. `AreaGuardRange=0` behält daher kein von null verschiedenes `GuardRange`: Es ist eine ausdrückliche Null und nimmt denselben Waffenreichweiten-Fallback. Die Überschreibung gilt nur, solange der aktuelle Auftrag des Objekts Area Guard ist; derselbe Typ behält auf normaler Wache, Patrouille, Bewegung oder Jagd seinen nativen Wert. Ohne Phobos binden beide Schlüssel nicht: Nach der Schalterentscheidung werden sie gelöscht, und `GetGuardRange` behält die native Form samt Obergrenze von 0x1000 Leptons.

Das Original verdoppelt die effektive Area-Guard-Reichweite, bevor es die Obergrenze anwendet. Eine acht Zellen große `AreaGuardRange` erreicht daher bereits das Standard-`MaxGuardRange=16`; `GuardRange=9` wird zu 18 Zellen und auf 16 begrenzt. `MaxGuardRange` gilt außerdem für die Modus-1-Reichweite der Bedrohungssuche und für Patrouille, deren Untergrenze von sieben Zellen (1792 Leptons) vor der Obergrenze angewendet wird. Das nicht verdoppelte Modus-0-Ergebnis, das eine `ThreatType=Range`-Abfrage beantwortet, wird unverändert zurückgegeben; die Obergrenze ist also keine allgemeine Grenze dieser Abfrage. Beide Schlüssel werden wie bei Phobos als vorzeichenbehaftete Lepton-Werte gelesen. Ein negativer Wert bleibt negativ: Die Control-0-Abfrage gibt ihn unverändert zurück, und eine Suche mit dieser Maske läuft keine Ringe; die verdoppelten Steuerwerte setzen ihn auf null (auf Control 2 gewinnt weiterhin die Patrouillenuntergrenze). Ein negatives `MaxGuardRange` begrenzt eine verdoppelte Reichweite ebenso auf diesen negativen Wert.

Quelle: Phobos ersetzt `TechnoClass::GetGuardRange @ 0x00707E60` durch einen Hook bei `0x00707E63` und setzt bei `0x00707F4B` fort (`src/Ext/Techno/Hooks.cpp`). Sein `GetGuardRange` liest `AreaGuardRange` vor dem Steuerargument, verdoppelt sowohl die Überschreibung als auch den `GuardRange`/Waffen-Fallback und begrenzt den verdoppelten Wert mit `MaxGuardRange`. `AreaGuardRange` ist ein `Nullable<Leptons>`, `MaxGuardRange` ein `Valueable<Leptons>` mit dem Konstruktorwert `Leptons(4096)` (16 Zellen) in `src/Ext/TechnoType/Body.h`; beide werden in `src/Ext/TechnoType/Body.cpp` gelesen.

## Zuständigkeit in VERA20K

- `rules/object_type.rs` — die Lepton-Werte `area_guard_range` und `max_guard_range` pro Typ sowie der Konstruktorstandard von 16 Zellen.
- `rules/object_type/reader.rs` — die beiden Phobos-Lesungen, einschließlich der `<default>`-Löschung für `AreaGuardRange`.
- `rules/ini_value.rs` — `read_phobos_nullable_leptons`, der `Nullable<Leptons>`-Leser und seine `ReadDouble`/F2I-Umwandlung.
- `rules/ruleset/config_hash.rs` — die nicht standardmäßigen Typwerte im Phobos-Konfigurationshash.
- `sim/combat/threat_range.rs` — `guard_range_leptons` (Überschreibung und Nullentscheidung), `guard_weapon_range` (wählt die Waffen-Fallback-Form nach dem Schalter), `stock_guard_weapon_range`/`turret_guard_weapon_range` (die native größere von Slot 0/1 und der Phobos-Stromturm) und `threat_range_leptons` (Verdopplung, Patrouillenuntergrenze und Obergrenze).
- `sim/combat/greatest_threat.rs` — entscheidet anhand desselben effektiven Wachwerts, ob die live Waffenreichweiten gelesen werden müssen; der Phobos-Zieltyp `AreaThreats` fragt denselben Besitzer nach `GetGuardRange(1)`.
- `sim/world/techno_ai/foot_patrol.rs` — Patrouille übergibt ihren Auftrag an denselben Reichweitenbesitzer.

## Abweichungen

- Die `MultiWeapon`-Erweiterung von Phobos fügt eine zweite Form des Waffen-Fallbacks hinzu: Bei einem Typ *ohne* Mehrfachtürme nimmt `GetMultiWeaponRange` die größte der `MultiWeapon.SelectCount` Slots, und dasselbe Maximum ersetzt bei `0x6F90DE` die Nullradius-Suchgrenze (`src/Ext/Techno/Hooks.MultiWeapon.cpp`). VERA hat `MultiWeapon`, `MultiWeapon.SelectCount` und `MultiWeapon.IsSecondary` nicht portiert; dieser Zweig bleibt daher ruhend und ein solcher Typ behält die größere von Slot 0 und 1. Auslöser: ein modifizierter `MultiWeapon`-Typ ohne ausdrückliches `GuardRange=`; Retail-Daten setzen keinen `MultiWeapon`-Schlüssel.
- Ein `AreaGuardRange=`-Wert, der nur aus Leerraum besteht, ist ungeprüft: Phobos' `Nullable::Read` hat dafür einen `INIClass::IsBlank`-Reset-Zweig (`src/Utilities/TemplateDef.h`), während VERA einen leeren Wert als nicht vorhanden liest und den Wert der darunterliegenden Schicht behält. Klärung bräuchte eine native Prüfung von `INIClass::ReadString`; Retail-Daten und die Phobos-Dokumentation verwenden keinen solchen Wert.
