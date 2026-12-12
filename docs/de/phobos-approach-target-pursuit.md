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

Das originale Approach schickt einen Mover zu einem Ring von Zellen um sein Ziel, mit dem Radius der eigenen Waffenreichweite. Zwei optionale Schlüssel lassen einen TechnoType stattdessen das Ziel selbst ansteuern und die Annäherung beenden, sobald es in Reichweite ist.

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

Ist `PursuitTarget=` an und beendet der Stop-Schlüssel den Aufruf nicht, setzt Approach das Objekt selbst als Ziel und kehrt zurück. Ist `StopWhenInRange=` an und das Ziel bereits in Reichweite, beendet Approach die Annäherung, statt eine weitere Ringzelle zu suchen. Ein Mover, der sich nicht wirklich bewegt, behält sein ausstehendes Ziel. Natives `StopMoving` leert das Locomotor-Ziel, entfernt aber keinen bereits festgelegten Head; `AbortMotion` leert nur NavCom, sodass der Mover diesen Head noch abschließen kann. Ein oben offener Transporter mit Passagieren überspringt das Anhalten, außer `OpenTopped.IgnoreRangefinding=yes`; VERA20K portiert diesen Schlüssel noch nicht und behandelt ihn wie den Standard `no`, also mit übersprungenem Anhalten.

## Native Stellen

- Verfolgung: Phobos `Hooks.Firing.cpp`, `DEFINE_HOOK(0x4D57EA, FootClass_ApproachTarget_PursuitTarget, 0x9)`, auf dem Zweig nach der Drop/Allow-Entscheidung (`0x4D57E4`). Der Hook ruft `FootClass::SetDestination(Target, 1)`, leert `EDI` und das Stackziel bei `0x10` und springt zum gemeinsamen Rücksprung `0x4D5A34`. Bei ausgeschaltetem Schlüssel laufen die Originalbefehle ab `0x4D57EA` weiter.
- Anhalten: Phobos `DEFINE_HOOK(0x4D5A34, FootClass_ApproachTarget_StopWhenInRange, 0x6)`, am In-Reichweite-Rücksprung von `0x4D5A2C`. Bei `closeEnough` kehrt der Hook zuerst für `InLimbo`, einen nicht wirklich bewegten Locomotor und einen oben offenen Transporter mit Passagieren ohne `OpenTopped.IgnoreRangefinding=yes` zurück; sonst ruft ein wahrer Typ- oder Globalwert `StopMoving()` und `AbortMotion()` auf. Der native Rücksprung bei `0x4D5A34` folgt in beiden Fällen.
- `FootClass::StopMoving` (Unit-vtable `+0x500`, `0x004D55C0`) ruft `+0x48` `Stop_Moving` des aktiven Locomotors auf; Drive `0x004AFE00` leert sein Ziel, behält aber einen festgelegten Head. `FootClass::AbortMotion @ 0x004DF0D0` leert nur NavComAux und NavCom. VERA20K führt sie in dieser Reihenfolge aus, mit den eigenen Folgeaktionen des Locomotors vor dem NavCom-Leeren.
- Quellen: `src/Ext/Techno/Hooks.Firing.cpp`, `src/Ext/Rules/Body.cpp`, `src/Ext/Rules/Body.h` und `src/Ext/TechnoType/Body.cpp`.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: `[General] ApproachTarget.StopWhenInRange`, sein Alias und der false-Konstruktorwert.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: beide TechnoType-Schlüssel, ihre Aliasse und der nullable Stop-Wert je Typ.
- `sim/movement/foot_approach.rs`: `approach_stop_when_in_range` löst erst den Typ, dann den Globalwert auf; `stop_approach_motion` stoppt den aktiven Locomotor und leert danach NavCom, nur solange `Is_Really_Moving_Now` gilt; der Approach-Rumpf setzt das Objektziel vor der NavCom-Neuberechnung. Akteure mit einem der Schlüssel nehmen den seriellen Approach, damit der parallele Zielplaner ihr Ziel nicht durch eine Ringzelle ersetzt.
- `rules/ruleset/config_hash.rs`: `phobos-approach-target-v1`, nur für ausdrücklich gesetzte Werte bei eingeschaltetem Phobos.
