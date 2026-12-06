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
  Sie verwenden Phobos' Bedrohungswert: `ThreatPosed`, ein positives
  `SpecialThreatValue` mal `TargetSpecialThreatCoefficientDefault`, den
  `EnemyHouseThreatBonus` des Zielhauses, Schaden und Entfernungsdämpfung.
  Der Wert behält die C++-`double`-Arithmetik und wird als `f64` verglichen;
  ein nativer Ganzzahl-Score wird exakt umgewandelt, sodass die gemeinsame Suche
  Phobos' Bruchteilsunterschiede nicht verliert.
- Die `…Type…`-Aktionen lesen das Argument als Schlüssel in `[AITargetTypes]`;
  die `RandomAttackType…`-Aktionen ziehen einen Eintrag aus dieser Liste und
  speichern ihn als Phobos' `IdxSelectedObjectFromAIList` am Team, sodass eine
  spätere Zufallsaktion ihn wiederverwendet; eine einfache `…Type…`-Aktion
  löscht ihn. Phobos' `EvaluateObjectWithMask` ignoriert den gezogenen Index
  bei der Kandidatenprüfung, sodass jeder Eintrag der Liste wählbar bleibt.
  Eine Zufallsaktion ohne lebenden, verfügbaren Feind in ihrer Liste endet
  sofort; eine einfache Listenaktion mit fehlender oder leerer Liste bleibt in
  der Zeile stehen.
- Aktion `12000` (`WaitIfNoTarget`) setzt die Wiederholungszahl der nächsten
  Angriffsaktion: ein positiver Wert wartet so oft, ein nichtpositiver ohne
  Limit. Jeder fehlgeschlagene Scan startet einen 30-Frame-Timer und bleibt in
  derselben Zeile. Findet ein Scan ein Ziel, löscht er die Wartezustände;
  findet er keines, löscht er die gespeicherte Zufallswahl.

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

## Sichere Abweichung

- Bei `inrange` dereferenziert Phobos bei einem Waffenplatz ohne Waffe (ein Typ
  ohne Waffe) die fehlende `WeaponType` beim Lesen von `Range` und stürzt dort
  ab. VERA behandelt die fehlende Waffe als Reichweite null: Ein nicht
  deckungsgleiches Ziel wird abgelehnt und der Scan läuft weiter. Ein negativer
  `SelectWeapon`-Index wird wie bei Phobos vor der Dereferenzierung abgelehnt.

## Reste

Keine bekannten Reste für dieses Feature.
