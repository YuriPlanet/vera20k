---
layout: default
title: "Optionaler Phobos-Zielzonenscan"
lang: de
---

# Optionaler Phobos-Zielzonenscan

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieser Schlüssel entscheidet darüber, ob eine Einheit, die etwas zum Angriff sucht, ein Ziel auswählen darf, zu dem sie nicht fahren kann: über das Wasser, eine Klippe hinauf oder in einer abgeschlossenen Bucht. Es funktioniert in jedem Build: Der Schlüssel in den Regeln, im Modus oder auf der Karte schaltet Phobos für das Spiel ein ([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[SOMETECHNO]             ; TechnoType
TargetZoneScanType=same  ; same, any or inrange
```

Eine Jagdeinheit, ein Teammitglied, dessen Skript eine Art Ziel angreift (Skriptaktionen 0 und 57), oder ein Teammitglied, das eine von Phobos' eigenen Angriffsaktionen (10000–10017) ausführt, schaut sich jedes Objekt auf der Karte an und überspringt diejenigen außerhalb seiner eigenen Bewegungszone, dem Bereich, den sein `MovementZone` von seinem Standort aus erreichen kann.

- `same` (Standard): Sie werden wie im Original übersprungen.
- `any`: Es kann sie auswählen.
- `inrange`: Es kann eine auswählen, wenn die Waffe, die es gegen es verwenden würde, es von der passierbaren Zelle erreicht, die ihm am nächsten liegt, und zwar wie bei einer Einheit seiner `SpeedType` und `MovementZone`.

Flugzeuge und Gebäude haben keine Bewegungszone und sind nie eingeschränkt, und die Ringscans der Bewachungseinheiten werden nicht verändert. Sobald Phobos spielt, sucht `same` die Zone eines Gebäudeziels in der oberen linken Zelle und nicht in der Mitte, wie es Phobos tut.

Quelle: `TechnoTypeExt` liest den Schlüssel (`src/Ext/TechnoType/Body.cpp`) und `TechnoExt::AllowedTargetByZone` (`src/Ext/Techno/Body.cpp`) führt den Test über die Hooks `TechnoClass_GreatestThreat_MapZoneSetContext` (0x6F9C67) und `TechnoClass_EvaluateObject_MapZone` (0x6F7E47) in `src/Ext/Techno/Hooks.TargetEvaluation.cpp` durch, die den Originaltest bei 0x6F7E47..0x6F7EA1 in ersetzen `TechnoClass::Evaluate_Candidate`.

## Phobos-Angriffsaktionen

Die Aktionen 10000–10017 sind Phobos' eigene Angriffsmissionen. Sie verwenden denselben Scan und damit denselben Zonentest:

- `10000`–`10004` wählen das nächste Ziel, `10005`–`10009` das entfernteste.
- `10010`–`10013` wählen die nächste Bedrohung, `10014`–`10017` die entfernteste.
- Die `…Type…`-Aktionen lesen das Argument als Schlüssel in `[AITargetTypes]`; die `RandomAttackType…`-Aktionen ziehen einen Eintrag aus dieser Liste.

```ini
[AITargetTypes]
0=HTNK,MTNK
```

Die `Repeat…`-Aktionen greifen weiter an, bis das Team kein Ziel oder keine Munition mehr hat; die `Single…`-Aktionen enden nach einem Ziel.

## Wo VERA20K es besitzt

- `rules/object_type.rs` – der Lesevorgang pro Typ (`TargetZoneScanType`).
- `rules/ruleset/loading.rs` – die Listen aus `[AITargetTypes]`.
- `rules/phobos_switch.rs` – ob Phobos spielt (`RuleSet::phobos`).
- `sim/combat/greatest_threat.rs` – der Zonentest (`zone_admits`) und die Beibehaltungsreihenfolge beim Scannen jedes Objekts.
- `sim/team_script_vm/actions/phobos_attack.rs` – Aktionstabelle, Listenauswahl, Zielzuweisung und Wiederholung.

## Reste

- Bei `inrange` führt ein Waffenplatz, der keine Waffe enthält (ein Typ ohne Waffe), dazu, dass die Einheit das Ziel überspringt; Phobos würde die fehlende Waffe erkennen.
- Die Aktionen für die nächste/entfernteste Bedrohung verwenden den nativen Bedrohungswert des gemeinsamen Scans statt Phobos' eigener Bedrohungswertformel; die `…Closer…`- und `…Farther…`-Distanzaktionen verwenden die Anführerentfernung.
- Phobos' 30-Frame-Wartezeit ohne Ziel und Aktion 12000 (`WaitIfNoTarget`) sind nicht portiert; eine `Repeat…`-Aktion ohne Ziel endet beim selben Besuch.
- Eine `RandomAttackType…`-Aktion beschränkt diese Zielsuche auf den gezogenen Eintrag und zieht beim nächsten Mal neu; Phobos speichert den gezogenen Eintrag am Team, und sein `EvaluateObjectWithMask` akzeptiert jeden Eintrag der Liste.
