---
layout: default
title: "Optionaler Phobos-Zielzonenscan"
lang: de
---

# Optionaler Phobos-Zielzonenscan <a id="optional-phobos-target-zone-scan"></a>

[English](../phobos-target-zone.md) · [简体中文](../zh-CN/phobos-target-zone.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Dieser Schlüssel entscheidet darüber, ob eine Einheit, die etwas zum Angriff sucht, ein Ziel auswählen darf, zu dem sie nicht fahren kann: über das Wasser, eine Klippe hinauf oder in einer abgeschlossenen Bucht. Es funktioniert in jedem Build: Der Schlüssel in den Regeln, im Modus oder auf der Karte schaltet Phobos für das Spiel ein ([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[SOMETECHNO]             ; TechnoType
TargetZoneScanType=same  ; same, any or inrange
```

Eine Jagdeinheit oder ein Teammitglied, dessen Skript eine Art Ziel angreift (Skriptaktionen 0 und 57), schaut sich jedes Objekt auf der Karte an und überspringt diejenigen außerhalb seiner eigenen Bewegungszone, dem Bereich, den es durch seine `MovementZone` von seinem Standort aus erreichen kann.

- `same` (Standard): Sie werden wie im Original übersprungen.
- `any`: Es kann sie auswählen.
- `inrange`: Es kann eine auswählen, wenn die Waffe, die es gegen es einsetzen würde, es von der passierbaren Zelle erreicht, die ihm am nächsten liegt, und zwar wie bei einer Einheit seiner `SpeedType` und `MovementZone`.

Flugzeuge und Gebäude haben keine Bewegungszone und sind nie eingeschränkt, und die Ringscans der Bewachungseinheiten werden nicht verändert. Sobald Phobos spielt, sucht `same` die Zone eines Gebäudeziels in der oberen linken Zelle und nicht in der Mitte, wie es Phobos tut.

Quelle: `TechnoTypeExt` liest den Schlüssel (`src/Ext/TechnoType/Body.cpp`) und `TechnoExt::AllowedTargetByZone` (`src/Ext/Techno/Body.cpp`) führt den Test über die Hooks `TechnoClass_GreatestThreat_MapZoneSetContext` (0x6F9C67) und `TechnoClass_EvaluateObject_MapZone` (0x6F7E47) in `src/Ext/Techno/Hooks.TargetEvaluation.cpp` durch, die den Originaltest bei 0x6F7E47..0x6F7EA1 in `TechnoClass::Evaluate_Candidate` ersetzen.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs` – der Lesevorgang pro Typ (`TargetZoneScanType`).
- `rules/phobos_switch.rs` – ob Phobos spielt (`RuleSet::phobos`).
- `sim/combat/greatest_threat.rs` – der Zonentest (`zone_admits`) beim Scannen jedes Objekts.

## Reste <a id="residuals"></a>

- Die eigenen Angriffsskriptaktionen von Phobos, die denselben Test durchführen, werden nicht portiert.
- Bei `inrange` führt ein Waffenplatz, der keine Waffe enthält (ein Typ ohne Waffe), dazu, dass die Einheit das Ziel überspringt; Phobos würde die fehlende Waffe erkennen.
