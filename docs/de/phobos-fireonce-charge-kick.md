---
layout: default
title: "FireOnce-Reset, Ladegeschwindigkeit des Ladeturms und Auswurf von Flugzeugpassagieren"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# FireOnce-Reset, Ladegeschwindigkeit des Ladeturms und Auswurf von Flugzeugpassagieren

Drei Phobos-WeaponType-Schlüssel, die nur gelesen werden, solange Phobos in den Regeln aktiv ist.

## FireOnce.ResetSequence

```ini
[SOMEWEAPON]
FireOnce.ResetSequence=true    ; Boolean, Standard true
```

Bei `FireOnce=true` löscht ein Schuss normalerweise sein Ziel und setzt über `InfantryClass::Assign_Target` (`0x0051B1F0`) die Feuersequenz des Infanteristen zurück. Mit `FireOnce.ResetSequence=no` bleibt das Ziel weiterhin gelöscht, aber die Feuersequenz läuft weiter, wenn noch Frames übrig sind.

Phobos' Hook `TechnoClass_FireAt_FireOnce` (`Ext/Techno/Hooks.Firing.cpp:899`, `0x006FF905`) liegt im Team-Zweig des FireOnce-Endes für Infanterie (`0x006FF8F1..0x006FF923`). Er setzt `InfantryExt::SkipTargetChangeResetSequence` vor `TeamClass::Assign_Mission_Target` (`0x006E9050`). Die nächste Zielzuweisung mit `NULL` verbraucht die Markierung in `InfantryClass_AssignTarget_FireOnce` (`Ext/Techno/Hooks.Misc.cpp:884`, Hook `0x0051B20E`, Fortsetzung `0x0051B255`): Sie löscht `IsFiring` und die Markierung, überspringt `Do_Action` und setzt danach mit dem Löschen der Zielkette fort. VERA20K speichert die Markierung in `InfantryMissionLeaf`, setzt sie in `fireat_tail` und verbraucht sie in `infantry_target_change_action`; nur eine gesetzte Markierung geht in den Welthash ein.

## ChargeTurret.Delays

```ini
[SOMEWEAPON]
ChargeTurret.Delays=10,20,30   ; Ganzzahlliste, Spielframes; Standard leer
```

Bei einer Einheit mit `IsChargeTurret=true` zählt die Original-Animation des Ladeturms den Rearm-Timer der Waffe herunter (`ROF`, `Burst.Delays`, Modifikatoren). `ChargeTurret.Delays=` liefert stattdessen ein Intervall je Burst-Schuss: Der 0-basierte Burst-Slot wird verwendet, oder der letzte Eintrag, wenn die Liste kürzer ist. Die Werte sind rohe Frames und werden nicht mit ROF-Modifikatoren skaliert.

Einträge `0` oder negativ entsprechen Phobos' `SetChargeTurretDelay` (`Ext/Techno/Hooks.Firing.cpp:997`, Hooks `0x006FE4A4` und `0x006FF29E`): `ChargeTurretDelay` bleibt bei der Rearm-Dauer der Waffe, und `ChargeTurretTimer` wird weder gestartet noch neu gestartet. Ein positiver Eintrag schreibt den Wert in `ChargeTurretDelay` und startet `TechnoExt::ChargeTurretTimer` damit. `TechnoClass_AI_ChargeTurret` (Hook `0x006FA540`, Phobos `Ext/Techno/Hooks.cpp:225`) liest diesen Timer, solange `HasStarted()` wahr ist, und fällt sonst auf den Rearm-Timer zurück; ein nicht gestarteter, abgelaufener Timer wird auf den gestoppten Zustand gesetzt. Der Timer liegt in `TurretSelection` und wird gespeichert; alte Spielstände laden ihn gestoppt.

Der normale FireAt-Pfad und der DiskLaser-Pfad übergeben beide den erhöhten Burst-Index, sodass `ChargeTurret.Delays` denselben Slot nutzt wie Phobos mit `CurrentBurstIndex - 1` bei `Burst > 1` (sonst Slot `0`).

## KickOutPassengers

```ini
[General]
AircraftWeapon.KickOutPassengers=true   ; Boolean, Standard true

[SOMEWEAPON]
KickOutPassengers=                     ; Boolean, Standard vom [General] geerbt
```

Standardmäßig wirft ein Flugzeug mit Passagier diesen zuerst ab (`Drop_Payload @ 0x00415C60`), statt zu feuern. Mit `KickOutPassengers=no` (oder global `no`, wenn die Waffe nichts überschreibt) überspringt `AircraftClass::Fire_At` (`0x00415EE0`) den Passagierzweig bei `0x00415EEE` und führt `TechnoClass::FireAt` normal aus.

Phobos' `AircraftClass_Fire_KickOutPassengers` (`Ext/Aircraft/Hooks.cpp:455`, Hook `0x00415EEE`, Fortsetzung `0x00415F08`) liest die Waffe am `SelectWeapon(Target)`-Index von `Fire_At`. VERA20K wählt die Waffe eines Schusses nur einmal aus und reicht denselben Waffenindex an die Passagierprüfung von `Fire_At` weiter, die den Waffenwert liest; eine fehlende Waffe oder Auswahl, ausgeschaltetes Phobos oder unveränderter Global-/Standardwert behalten den Original-Auswurf. `<none>` löscht eine Waffenüberschreibung, sodass wieder `[General] AircraftWeapon.KickOutPassengers` geerbt wird.

## Mehrspieler

`FireOnce.ResetSequence` und `KickOutPassengers` wirken bei eingeschaltetem Phobos auf ein Match und gehen mit ihren nicht-standardmäßigen effektiven Werten unter eigenen Tags in die Simulationskonfigurations-Prüfsumme ein (`phobos-weapon-fireonce-reset-sequence-v1`, `phobos-aircraft-weapon-kick-out-passengers-v1`). `ChargeTurret.Delays` steuert nur das Zeitverhalten der Turmaufladungsanimation und bleibt wie andere reine Darstellungseinstellungen aus der Mehrspieler-Regelprüfsumme heraus. Bei ausgeschaltetem Phobos oder nur Originalwerten wird kein Tag und kein Byte hinzugefügt.

## Zuständigkeit in VERA20K

- `rules/weapon_type.rs`: die drei WeaponType-Felder, Phobos-Leser und effektive Zugriffe.
- `rules/ruleset/general.rs`: `aircraft_weapon_kick_out_passengers`.
- `rules/ruleset/config_hash.rs`: die beiden Mehrspieler-Prüfsummenblöcke.
- `sim/combat/world_fire.rs`: `fireat_tail` setzt die FireOnce-Markierung; beide Rearm-Pfade übergeben Verzögerungen und Burst-Slot.
- `sim/game_entity/gunner.rs`: `TurretSelection.charge_turret_timer`, `rearm_after_fire`, `update_charge_turret` und `charge_turret_rests`.
- `sim/mission/leaf.rs`, `sim/movement/infantry_action.rs`, `sim/mission/concrete_effects.rs`: FireOnce-Markierung und Nullziel-Überspringen.
- `sim/aircraft/fire_at.rs`, `sim/combat/aircraft_release.rs`: Passagier-Auswurfschalter und Waffensuche.

## Kompatibilitätshinweise

- Der FireOnce-Hook gilt für Infanterie in einem Team (der ursprüngliche Team-Zweig); Infanterie ohne Team behält den Original-Sequenzreset.
- `ChargeTurret.Delays` ist nur ein Animations- und Zeitbudget; Nachladen, Munition oder Schaden der Waffe ändern sich nicht.
- Alte Spielstände ohne `charge_turret_timer` laden ihn im gestoppten Zustand, was auch dem Originalverhalten entspricht.