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

Die Aktionen 10000–10017 sind Phobos' eigene Angriffsmissionen. Ihr Argument
ist `EvaluateObjectWithMask`s Zieltyp 1–37, nicht die native
`Greatest_Threat`-Maske. Der Scan läuft daher direkt über
`TechnoClass::Array`, ohne den nativen Radius, die Klassenbits und den
Ringlauf:

- `10000`–`10004` wählen das nächste Ziel, `10005`–`10009` das entfernteste.
- `10010`–`10013` wählen die nächste Bedrohung, `10014`–`10017` die entfernteste.
  Sie verwenden Phobos' Bedrohungswert: `ThreatPosed`, ein positives
  `SpecialThreatValue` mal `TargetSpecialThreatCoefficientDefault`, den
  `EnemyHouseThreatBonus` des Zielhauses, Schaden und Entfernungsdämpfung.
  Der Wert behält die C++-`double`-Arithmetik und wird als `f64` verglichen;
  ein nativer Ganzzahl-Score wird exakt umgewandelt.
- Die `…Type…`-Aktionen lesen das Argument als Schlüssel in `[AITargetTypes]`;
  die `RandomAttackType…`-Aktionen ziehen einen Eintrag und speichern ihn als
  Phobos' `IdxSelectedObjectFromAIList` am Team; eine einfache `…Type…`-Aktion
  löscht ihn. `EvaluateObjectWithMask` ignoriert den gezogenen Index, sodass
  jeder Listeneintrag wählbar bleibt.
- Zieltypen 1–37 (nicht neutral, sofern nicht anders angegeben):
  1 alles; 2 Nicht-Fahrzeug-Gebäude; 3 Erzsammler/Ressourcensammler;
  4 Infanterie; 5 Fahrzeuge, Flugzeuge und fahrzeugartige Gebäude;
  6 Fabriken; 7 Basisverteidigungen; 8 Hausbedrohungen (aktuelles Ziel des
  Ziels ist der Anführer oder Abstand innerhalb des vierfachen aktuellen/
  sekundären Waffenbereichs des Ziels bzw. des doppelten `GuardRange` des
  Anführers); 9 Kraftwerke;
  10 besetzte Gebäude (neutral erlaubt); 11 `Capturable=yes` und
  `NeedsEngineer=yes` (neutral erlaubt); 12 Raffinerien/Ressourcengebäude und
  Nicht-Erzsammler-Ressourcenfahrzeuge; 13 Gedankenkontrollwaffen;
  14 Flugzeuge, Jumpjets oder fliegende Objekte; 15 Marine- oder Wasserobjekte;
  16 Störer; 17 Nicht-Marine-Bodenfahrzeuge, fahrzeugartige Gebäude oder
  gelandete Flugzeuge; 18 Wirtschaft; 19 Infanteriefabriken; 20
  Nicht-Marine-Fahrzeugfabriken; 21 Flugzeugfabriken/Landeplätze; 22 Radar/
  Spionagesatellit; 23 `[AI] BuildTech=`; 24 Marinewerften; 25 Superwaffen;
  26 Bauhöfe oder `BaseUnit=`-Fahrzeuge; 27 Neutrale (neutral erforderlich);
  28 Tarn-/Lückengeneratoren; 29 Radarstörer; 30 Inhibitoren; 31
  Nicht-Gebäude-Marine-/Wasserobjekte; 32 Nicht-Gebäude oder
  fahrzeugartige/Ressourcengebäude; 33 eroberbare Gebäude (neutral erlaubt);
  34 Objekte in `GuardRange` des Anführers; 35 beliebige Einheitenfabriken;
  36 nicht verteidigende Nicht-Fahrzeug-Gebäude; 37 Brückenreparaturhütten
  (neutral erlaubt).
- Beim Scannen von Marinezielen überspringt ein Anführer mit
  `NavalTargeting=0` (`Underwater_Never`) oder `6` (`Naval_None`) ein voll
  getarntes `Naval=yes`-, `Underwater=yes`-U-Boot; andere Werte behalten es.
- Aktion `12000` (`WaitIfNoTarget`) setzt die Wiederholungszahl der nächsten
  Angriffsaktion: positiv wartet so oft, nichtpositiv ohne Limit. Ein
  fehlgeschlagener Scan löscht die Zufallswahl; mit Wiederholungen startet die
  Aktion einen 30-Frame-Timer und bleibt in der Zeile. Ein Treffer löscht die
  Wartezustände.
- Kein Anführer, ein gelandetes flughafengebundenes Flugzeug unter seinem
  `Ammo=` oder ein Team ohne bewaffnete lebende Mitglieder und ohne Agenten-
  bzw. Engineer-Modus löscht Warten und Zufallswahl und endet ohne
  Angriffskoordination.
- Ein gehaltenes Fokusziel wird bei jedem Besuch geprüft: lebend, mit der
  aktuellen Waffe wählbar, nicht freundlich (außer gedankenkontrolliert),
  nicht immun und nicht illegal. Sonst wird es gelöscht und neu gewählt.
- Unterwasser-Einheiten mit `LandTargeting=Land_Not_OK` und Landziel wechseln
  zu `Area_Guard`; gelandete Flugzeuge mit Munition erhalten ein Angriffsziel;
  Spione betreten, C4-Infanterie sabotiert, Ingenieure erobern.
- `OnlyTargetHouseEnemy=` nutzt den aktuellen `EnemyHouseIndex` des
  Anführerhauses; ohne Feindhaus ist der Filter aus. `Repeat…` greift weiter an,
  bis das Ziel stirbt oder eine Teambedingung endet; `Single…` endet nach einem
  Ziel. Ein Teammitglieds-Kill des Fokus setzt `LastKillWasTeamTarget`:
  Nicht-Repeat endet, Repeat wählt neu.

```ini
[AITargetTypes]
0=HTNK,MTNK
```

## Wo VERA20K es besitzt

- `rules/object_type.rs` – der Lesevorgang pro Typ (`TargetZoneScanType`).
- `rules/ruleset/loading.rs` – die Listen aus `[AITargetTypes]`.
- `rules/phobos_switch.rs` – ob Phobos spielt (`RuleSet::phobos`).
- `sim/combat/greatest_threat.rs` – Zieltypen 1–37
  (`phobos_target_matches`), der direkte Objektlauf
  (`phobos_greatest_threat`), der Zonentest (`zone_admits`) und die Reihenfolge.
- `sim/team_script_vm/actions/phobos_attack.rs` – Aktionstabelle,
  Listenauswahl, Teambedingungen, Fokusprüfung, Zielzuweisung, Mitgliedszweige
  und Wiederholung.

## Sichere Abweichung

- Bei `inrange` dereferenziert Phobos bei einem Waffenplatz ohne Waffe die
  fehlende `WeaponType` beim Lesen von `Range` und stürzt dort ab. VERA
  behandelt die fehlende Waffe als Reichweite null: Ein nicht deckungsgleiches
  Ziel wird abgelehnt und der Scan läuft weiter. Ein negativer
  `SelectWeapon`-Index wird wie bei Phobos vor der Dereferenzierung abgelehnt.
- Phobos' `CDTimerClass::Completed` ist false, wenn er nie gestartet wurde;
  VERAs `CdTimer::expired` behandelt einen nie gestarteten Timer als
  abgelaufen. Die Angriffsaktion startet den 30-Frame-Timer nur, solange
  `phobos_wait_no_target_attempts != 0`; ohne 12000 endet der erste Fehlschlag
  daher sofort, mit 12000 wartet er 30 Frames.

## Reste

- Zieltypen 33/37 prüfen nur `Capturable=` / `BridgeRepairHut=` und lesen
  `MapClass::IsLinkedBridgeDestroyed` nicht; eine Hütte auf einer intakten
  Brücke kann daher gewählt werden.
- `ForceGlobalOnlyTargetHouseEnemy` (Aktion 14004) ist nicht an den
  Hauszustand von VERA angeschlossen; die Teamebene `OnlyTargetHouseEnemy=`
  ist es.
