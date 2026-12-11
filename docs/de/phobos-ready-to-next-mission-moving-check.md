---
layout: default
title: "Optionale Phobos-Prüfung vor der nächsten Mission"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Prüfung vor der nächsten Mission

Das Original weigert sich, die aktuelle Mission zu beenden, solange der
Locomotor „bewegt sich" meldet; eine Einheit — auch ein Jumpjet oder ein
Schweber, der nicht zellenweise fährt — muss also anhalten, bevor sie den
nächsten Befehl annimmt. Phobos macht diese Lesung konfigurierbar.

```ini
[General]
ReadyToNextMission.MovingCheck=   ; boolean, Standard false (die Lesung entfällt)
```

`UnitClass::Is_Ready_To_Commence @ 0x00744270` liest `Is_Moving_Now` bei
`0x007442D6`; `InfantryClass::Is_Ready_To_Commence @ 0x00521B60` liest es bei
`0x00521BA7`. Phobos' Hooks an diesen Adressen antworten `false`, ohne den
Locomotor zu fragen, es sei denn der Schlüssel behält die Original-Lesung,
die eingereihte Mission ist `Unload`, oder die aktuelle Mission ist `Enter`,
`Capture`, `Eaten` oder `Sabotage`.
`[General] ReadyToNextMission.MovingCheck=yes` stellt die Originalverzögerung
wieder her; bei ausgeschaltetem Phobos wird der Schlüssel nicht gelesen.

Quelle: `FootClass_ReadyToNextMission_MovingCheck` bei `0x007442D6` und
`0x00521BA7` (`src/Misc/Hooks.BugFixes.cpp`, Hakenlänge 6) und die
`RulesExt`-Lesung `[General] ReadyToNextMission.MovingCheck` in
`src/Ext/Rules/Body.cpp`. Der Schlüssel allein schaltet Phobos für sein Spiel
ein.

## Wo VERA20K es besitzt

- `rules/ruleset/general.rs` — der Schlüssel, Standard false.
- `rules/ruleset/country_side.rs` — `ready_to_next_mission_moving_check`,
  antwortet mit der Originalverzögerung, solange Phobos aus ist.
- `sim/mission/readiness.rs` — `unit_ready_to_commence` und
  `infantry_ready_to_commence`, wobei `moving_check_applies` die Ausnahmen des
  Hooks trägt; eine übersprungene Lesung braucht keine Locomotor-Antwort.
- `sim/mission/authority.rs` — `evaluate_ready` löst den Wert einmal pro
  Bereitschaftsabfrage auf.

## Restpunkte

- Nur die Bewegungslesung ist konfigurierbar. Der Rest jedes
  Bereitschaftsprädikats (Deploy-Latches, Feuer- und Fallzustand,
  Fabrikkontakte und Infanterie-Doing) bleibt original.
- Mit eingeschaltetem Phobos entfällt die Verzögerung standardmäßig für jede
  Unit und Infantry, nicht nur für Jumpjets; das ist das Verhalten des Hooks.
  Der Wert geht in den Konfigurationsdigest ein, solange Phobos spielt, sodass
  ein Peer mit der Originalprüfung abgelehnt wird.
