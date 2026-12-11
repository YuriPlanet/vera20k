---
layout: default
title: "Ziel während ApproachTarget direkt verfolgen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ziel während ApproachTarget direkt verfolgen

Jeder VERA20K-Build enthält diese Phobos-Funktion. Regeln, Modus oder Karte schalten den Phobos-Schalter über einen der folgenden Schlüssel oder über `[General] Phobos=yes` ein; mit Originaldaten bleibt er aus und Approach behält sein Ringziel.

Das originale Approach schickt einen Mover zu einem Ring von Zellen um sein Ziel, mit dem Radius der eigenen Waffenreichweite. Zwei optionale Schlüssel lassen einen TechnoType stattdessen das Ziel selbst ansteuern und anhalten, sobald es in Reichweite ist.

```ini
[General]                                  ; rulesmd.ini
ApproachTarget.StopWhenInRange=no         ; Boolean, Standard no
[VehicleTypes]
0=TANK
[TANK]
ApproachTarget.PursuitTarget=no           ; Boolean, Standard no
ApproachTarget.StopWhenInRange=no         ; nullable Boolean, Standard nicht gesetzt
```

- `[TechnoType] ApproachTarget.PursuitTarget=` (Boolean, Standard no): Das Zielobjekt selbst wird Approach-Ziel, ähnlich der Verfolgung eines Kirov, statt einer Ringzelle. Die alte Schreibweise `AttackMove.PursuitTarget=` wird zuerst als Alias gelesen; bei beiden Schlüsseln gewinnt der kanonische.
- `[TechnoType] ApproachTarget.StopWhenInRange=` (nullable Boolean, Standard nicht gesetzt): true hält den Mover an, sobald das Ziel in Reichweite ist, und behält das Ziel. Nicht gesetzt erbt `[General] ApproachTarget.StopWhenInRange=`.
- `[General] ApproachTarget.StopWhenInRange=` (Boolean, Standard no): globaler Rückfall. Die alte Schreibweise `AttackMove.StopWhenTargetAcquired=` wird zuerst als Alias gelesen.
- Ein `no` am Typ überschreibt ein globales `yes`; eine geerbte Einstellung lässt sich so für einen Typ abschalten.
- `PursuitTarget=` und `StopWhenInRange=` gelten für Infanterie und Fahrzeuge, also für alle Mover der Foot-Klasse.
- Beide Schlüssel sind Phobos-Eingaben: Mit `[General] Phobos=no` werden sie ignoriert und öffnen den Schalter nicht.

Ist `PursuitTarget=` an und das Ziel noch nicht in Reichweite, setzt Approach das Objekt selbst als Ziel und kehrt zurück. Ist `StopWhenInRange=` an und das Ziel bereits in Reichweite, hält Approach den Mover an, statt die Annäherung fortzusetzen. Ein Mover, der sich nicht wirklich bewegt, behält sein ausstehendes Ziel. Ein oben offener Transporter mit Passagieren überspringt das Anhalten, außer `OpenTopped.IgnoreRangefinding=yes`; VERA20K portiert diesen Schlüssel noch nicht und behandelt ihn wie den Standard `no`, also mit übersprungenem Anhalten.

## Native Stellen

- Verfolgung: Phobos `Hooks.Firing.cpp`, `DEFINE_HOOK(0x4D57EA, FootClass_ApproachTarget_PursuitTarget, 0x9)`, auf dem Zweig nach der Drop/Allow-Entscheidung (`0x4D57E4`). Der Hook ruft `FootClass::SetDestination(Target, 1)`, leert `EDI` und das Stackziel bei `0x10` und springt zum gemeinsamen Rücksprung `0x4D5A34`. Bei ausgeschaltetem Schlüssel laufen die Originalbefehle ab `0x4D57EA` weiter.
- Anhalten: Phobos `DEFINE_HOOK(0x4D5A34, FootClass_ApproachTarget_StopWhenInRange, 0x6)`, am In-Reichweite-Rücksprung von `0x4D5A2C`. Bei `closeEnough` kehrt der Hook zuerst für `InLimbo`, einen nicht wirklich bewegten Locomotor und einen oben offenen Transporter mit Passagieren ohne `OpenTopped.IgnoreRangefinding=yes` zurück; sonst ruft ein wahrer Typ- oder Globalwert `StopMoving()` und `AbortMotion()` auf. Der native Rücksprung bei `0x4D5A34` folgt in beiden Fällen.
- `FootClass::Stop_Moving @ 0x004DF0D0` leert NavComAux und NavCom; `AbortMotion` ist der Stop-Slot des aktiven Locomotors. VERA20K ruft beide auf und wendet ihre Folgeaktionen an.
- Quellen: `src/Ext/Techno/Hooks.Firing.cpp`, `src/Ext/Rules/Body.cpp`, `src/Ext/Rules/Body.h` und `src/Ext/TechnoType/Body.cpp`.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: `[General] ApproachTarget.StopWhenInRange`, sein Alias und der false-Konstruktorwert.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: beide TechnoType-Schlüssel, ihre Aliasse und der nullable Stop-Wert je Typ.
- `sim/movement/foot_approach.rs`: `approach_stop_when_in_range` löst erst den Typ, dann den Globalwert auf; `stop_approach_motion` leert NavCom und stoppt den aktiven Locomotor nur, solange `Is_Really_Moving_Now` gilt; der Approach-Rumpf setzt das Objektziel vor der NavCom-Neuberechnung. Akteure mit einem der Schlüssel nehmen den seriellen Approach, damit der parallele Zielplaner ihr Ziel nicht durch eine Ringzelle ersetzt.
- `rules/ruleset/config_hash.rs`: `phobos-approach-target-v1`, nur für ausdrücklich gesetzte Werte bei eingeschaltetem Phobos.
