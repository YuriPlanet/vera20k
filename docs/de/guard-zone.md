---
layout: default
title: "Schutzzone"
lang: de
---

# Schutzzone

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Eine VERA-Funktion nach dem Vorbild von *Command & Conquer: Generals* und
*Zero Hour*; das originale Red Alert 2 / Yuris Rache kennt keinen dauerhaften
Luftpatrouillen-Befehl.

- **Kampfeinheiten & Produktionsgebäude**: bewaffnete Bodeneinheiten, Flugzeuge
  oder Produktionsgebäude (Kaserne, Waffenfabrik, Werft, Flugfeld) auswählen,
  **Gebiet bewachen** (**Ctrl+G**) drücken und dann mit Linksklick das zu
  schützende Gebiet wählen.
- **Unterstützungs-/Superwaffengebäude**: eines oder mehrere
  Unterstützungsgebäude auswählen (keine mobilen Einheiten), **Guard** (**G**)
  drücken und mit Linksklick das Unterstützungsgebiet wählen. So bleibt bei
  Gebäuden mit Doppelrolle wie dem Hauptquartier der US-Luftwaffe eindeutig:
  `Ctrl+G` setzt das Patrouillenziel seiner Flugzeuge (blauer Ring), während
  `G` die Absetzzone seiner Fallschirmjäger setzt (bernsteinfarbener Ring).
- Ein zweites Drücken der Bereitschaftstaste, ein Wechsel der Auswahl oder ein
  Rechtsklick hebt den Klick wieder auf.

Solange die Taste bereit ist, zeigt ein Kreis unter dem Cursor das bewachte
Gebiet (grün für Boden- oder gemischte Kräfte, himmelblau für Flugzeuge und
Flugfelder, bernsteinfarben für Unterstützungsgebäude, rot außerhalb des
Spielfelds). Solange bewachende Einheiten oder bewachte Gebäude ausgewählt sind,
bleiben ihre Wachkreise auf dem Boden sichtbar.

## Bodeneinheiten

- Infanterie und Fahrzeuge rücken im Angriffsmarsch (falls unterstützt) zum
  bewachten Gebiet vor und bekämpfen unterwegs angetroffene Feinde automatisch.
- Fernkampf-/Belagerungseinheiten (Waffenreichweite >= 6 Felder) halten an
  einem Halteabstand nahe dem Außenrand an, statt ins Zentrum zu stürmen; sie
  bevorzugen Ziele, die bereits in Waffenreichweite sind, und verengen ihre
  Verfolgungsgrenze auf den Wachumfang.
- Einheiten bleiben mindestens 3 Sekunden (`45` Ticks) an ein gültiges Ziel
  gebunden, damit Einheiten, die sich ausrichten oder drehen müssen (etwa
  Belagerungshubschrauber und Panzer), nie schwanken oder sich im Kreis drehen.
- Jede sichtbare feindliche Einheit oder Struktur, die den Wachradius (8 Felder)
  betritt, wird automatisch bekämpft, mit Bedrohungspriorität (bewaffnete
  Kämpfer und Basisverteidigungen zuerst) und einer Feuerverteilung gegen
  Überkill, unter Beachtung von Shroud (unerkundete Karte), Nebel des Krieges,
  Tarnung, Täuschung und den Zielregeln der Waffen.
- Vorübergehende Unsteuerbarkeit (etwa Mehrfachraketenwerfer beim Abschuss,
  EMP oder Chrono-Warp) pausiert Befehle, ohne den Wachauftrag zu annullieren.

## Luftfahrzeuge

- Flugzeuge mit Munition (oder unbegrenzter Munition) starten und fliegen in
  Reiseflughöhe eine fortlaufende Patrouillenbahn über dem bewachten Gebiet,
  ohne vorzeitig zu landen.
- Ziele werden nach Bedrohung priorisiert (Luftverteidigungen und
  Flugabwehreinheiten zuerst, dann bewaffnete Kampfbedrohungen nach Wirksamkeit
  der Sprengköpfe), und das Feuer wird auf Ziele verteilt, um Überkill zu
  vermeiden. Zusätzliche Flugzeuge mit begrenzter Munition behalten ihre Ladung
  im Orbit, wenn alle vorhandenen Ziele bereits stark gesättigt sind.
- Wenn einem Flugzeug mit begrenzter Munition die Munition ausgeht, kehrt es
  automatisch zu einem verbündeten Flugfeld (`UnitReload=yes`) zurück, um
  nachzuladen.
- Sobald es vollständig nachgeladen ist, startet es automatisch wieder, fliegt
  zum bewachten Gebiet zurück und nimmt die Patrouille auf.

## Produktions- & Unterstützungsgebäude

- **Produktionsgebäude (`Ctrl+G`)** (Kaserne, Waffenfabriken, Werften,
  Flugfelder) nehmen jede neu produzierte bewaffnete Einheit, die das Gebäude
  verlässt, automatisch in ihre Schutzzone auf.
- **Unterstützungs-/Superwaffengebäude (`G`)** (etwa Tech-Flughäfen,
  Hauptquartier der US-Luftwaffe, Atomraketensilos, Wetterkontrollgeräte,
  Psychic Dominators und Genetische Mutatoren) aktivieren ihre bereite
  Unterstützungsfähigkeit automatisch auf der Absetzzone:
  - **Pro Haus einmalige, geteilte Fähigkeiten** (`SuperWeaponPerBuilding=no`,
    etwa mehrere eroberte Tech-Flughäfen, die ein `ParaDropSpecial` teilen):
    Pro Fähigkeit bleibt eine globale Absetzzone; die zuletzt gesetzte Zone
    ersetzt die vorherige.
  - **Fähigkeiten pro Gebäude** (`SuperWeaponPerBuilding=yes`, VERA20ks
    Superwaffenlimit): Jedes Gebäude behält seine eigene Absetzzone und feuert,
    wenn sein eigener Schuss (`SuperWeaponInstance::charge_owner()`) bereit ist.
  - **Verstärkungen** (`ParaDrop`, `AmerParaDrop`, `UnitDelivery`, `DropPod`)
    landen bei Bereitschaft auf dem Wachzentrum und nehmen die gelandeten
    Einheiten automatisch in die Schutzzone auf.
  - **Offensivschläge** (`MultiMissile`, `LightningStorm`, `PsychicDominator`,
    `GeneticConverter`, `IonCannon`, `EMPulse`, `GenericWarhead`,
    `HunterSeeker`) feuern auf den dichtesten sichtbaren Feindcluster innerhalb
    der Schutzzone und halten das Feuer, wenn die Zone leer ist. Die Fähigkeiten,
    die erheblichen Eigenbeschuss verursachen können (`MultiMissile`,
    `LightningStorm`, `PsychicDominator`, `GeneticConverter`, `IonCannon`,
    `GenericWarhead`), überspringen außerdem Zielzellen, in deren
    Explosionssicherheitsradius (4 Felder) verbündete oder eigene Kräfte stehen;
    `EMPulse` und `HunterSeeker` zielen ohne diese Prüfung.
  - **Aufklärungsfähigkeiten** (`SpyPlane`, `PsychicReveal`, `SonarPulse`)
    starten bei Bereitschaft zum Wachzentrum.
- Ein manueller Sammelpunkt (`SetRally`) löscht nur die Fabrikbindung eines
  Produktionsgebäudes (eine unabhängige Unterstützungs-Absetzzone auf Gebäuden
  mit Doppelrolle bleibt bestehen); Stoppen, Verkaufen oder Verlust des Gebäudes
  hebt seine Bindungen auf.

## Was einen Wachauftrag beendet

- Ein weiteres Match wird gestartet.
- **Stop** drücken oder der Einheit einen neuen manuellen Befehl geben (Move,
  Attack, Deploy, Scatter, Guard, Formation Line oder Ferry), oder einen
  manuellen Sammelpunkt an einer bewachten Fabrik setzen.
- Der Einheit oder Fabrik einen neuen Schutzzonen-Befehl geben, der die
  vorherige Zone ersetzt.
- Die Einheit oder das Gebäude wird zerstört, wechselt den Besitzer, oder die
  Einheit steigt in ein Transportmittel.

## Kompatibilität

- Die Schutzzone ist lokale Spielereingabepolitik: Sie sendet nur gewöhnliche
  synchronisierte Befehle (`Move`, `Attack`, `AttackMove`, `Guard`, `Enter`,
  `LaunchSuperWeapon`).
- Nichts Neues geht über das Netzwerk; Spiele anderer Spieler müssen sie nicht
  kennen, und Replays zeichnen die erteilten Befehle automatisch auf.
- Aufträge gehören lokal zum Match, werden nicht in Speicherständen gesichert
  und nicht von Computergruppen verwendet.

## Tasten

Die Taste ist **Gebiet bewachen** (`GuardZone`) in der Kategorie VERA der
Tastaturoptionen (standardmäßig **Ctrl+G**) und kann dort neu belegt oder
entfernt werden. Unterstützungsgebäude verwenden die Standardtaste **Guard**
(**G**).

## Code

`src/app/input/guard_zone.rs` (mit `guard_zone/targeting.rs` und
`guard_zone/buildings.rs`) und `src/app/presentation/render/guard_zone_lines.rs`.
