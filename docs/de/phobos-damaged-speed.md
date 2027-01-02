---
layout: default
title: "Optionale Phobos-Geschwindigkeit bei Schaden"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Geschwindigkeit bei Schaden

VERA20K portiert das globale und das typbezogene Phobos-`DamagedSpeed`. Es
ersetzt den fest codierten Faktor `0.75`, den Drive und Ship nach ihren
Gelände- und Neigungsstufen auf einen Mover anwenden, solange dieser bei oder
unter `[AudioVisual] ConditionYellow` liegt. Der Code ist in jedem Build
enthalten; der Phobos-Schalter zur Laufzeit entscheidet, ob die Schlüssel
spielen.

```ini
[General]                       ; rulesmd.ini
DamagedSpeed=0.75               ; Float, Standard 0.75, Maximum 1.0

[VehicleTypes]
0=MTNK

[MTNK]                          ; rulesmd.ini, optionale Überschreibung
DamagedSpeed=0.75               ; Float; fehlt der Schlüssel, gilt [General]
```

Der ursprüngliche Test ist einschließlich: Ein Mover genau auf
`ConditionYellow` (Retail `50%`) erhält den Faktor bereits. Ein Wert über `1.0`
wird auf `1.0` begrenzt, damit ein beschädigter Mover nicht schneller als im
unbeschädigten Zustand wird. Ein nicht endlicher Wert wird abgelehnt und behält
`0.75`; ein negativer endlicher Wert bleibt erhalten, weil Phobos selbst keine
Untergrenze hat.

`DamagedSpeed` ist nur ein Multiplikator. Er ändert weder die Gesundheitsprüfung
noch die Gelände- oder Neigungsstufen oder das Beschleunigungs- und Bremsmodell
von Drive/Ship. Der Standard `0.75` sorgt dafür, dass ein Spiel ohne den
Schlüssel das ursprüngliche Ergebnis behält.

## Wo er wirkt

Nur die Bewegungswege Drive und Ship erreichen die Stufe für beschädigte Mover.
Infanterie, Flugzeuge, Hover und andere Fortbewegungsarten verwenden den Wert
nicht. Phobos hält den typbezogenen Schlüssel auf `UnitTypeExt`, daher trägt ihn
ein `[VehicleTypes]`-Abschnitt; ein auf einer anderen Familie wiederholter
Schlüssel wird ignoriert und schaltet Phobos nicht ein.

Der Multiplikator ist die letzte Operation auf der angeforderten
Geschwindigkeit. Danach folgt keine gemeinsame `1.0`-Begrenzung, daher kann eine
Anforderung bergab über `1.0` bleiben, genau wie beim ursprünglichen `fmul`.
Schneller als mit voller Geschwindigkeit auf ebenem Boden fährt das Fahrzeug
dadurch aber nie: Der ursprüngliche Setter begrenzt den angewendeten Anteil auf
`1.0`, bevor der jeweilige Schritt berechnet wird.

## Native Hooks

Phobos hakt die native Multiplikation für beschädigte Mover in beiden
Fortbewegungsklassen ab:

| Fortbewegung | Hook | Ersetzt |
| --- | --- | --- |
| Drive | `0x004B3DF0` | das ursprüngliche `fmul` mit seinem `0.75`-Operanden, danach Fortsetzung bei `0x004B3DF6` |
| Ship | `0x006A343F` | dieselbe native Multiplikation, Fortsetzung sechs Bytes später |

Der Hook liest das `Nullable<double>` der verknüpften `UnitExt` und fällt auf
`RulesExt::Global()->DamagedSpeed` zurück. Phobos liest den globalen Wert in
`RulesExt::LoadFromINIFile` (`RulesClass_Addition`, `0x668BF0`), sodass jede
Regelergänzung den vorherigen Skalar ersetzen kann; der Konstruktorwert ist
`0.75`. Der Typenleser verwendet dasselbe binary32-`Parser<double>`-Verhalten
wie Phobos, sodass ein geschriebenes `0.4` aus `0.4f32` erweitert wird und nicht
als binary64-Literal gelesen wird.

## Verantwortung in VERA20K

- `rules/native_processing` hält die Regel-Ebenen in Reihenfolge.
  `ObjectType::read` liest `DamagedSpeed` über `phobos_read` und
  `read_phobos_nullable_double`; `GeneralRules::damaged_speed` liest
  `[General]` über denselben Skalarleser. Jeder der beiden Schlüssel allein
  markiert das Spiel als Phobos.
- `rules/ruleset/general.rs` besitzt den globalen Wert (Standard `0.75`);
  `rules/object_type.rs` besitzt den nullbaren Typwert. Beide laufen durch
  `rules/phobos_damaged_speed.rs`, das die Obergrenze `1.0` anwendet.
- `rules/ruleset/country_side.rs` löst den effektiven Multiplikator auf:
  `RuleSet::damaged_speed_for` liefert den Typwert, dann den globalen Wert,
  dann den ursprünglichen `0.75`; bei ausgeschaltetem Phobos immer `0.75`.
- `sim/movement/track_speed.rs` und `sim/movement/track_fresh.rs` tragen den
  aufgelösten Wert in die Berechnung des neuen Track-Ziels.
  `sim/pathfinding/terrain_speed.rs` wendet ihn nach Gelände und Neigung an,
  sodass Drive und Ship denselben Besitzer nutzen.
- `rules/ruleset/config_hash.rs` enthält den globalen Wert und jede
  typbezogene Überschreibung, damit ein Mehrspielerraum keine Spiele mit
  unterschiedlichen Antworten mischt.
- Tests decken die Regelsuche, den Phobos-aus-Pfad, die Obergrenze sowie das
  neue Drive-Ziel mit Typüberschreibung und globalem Rückfall ab.

## Kompatibilitätshinweise

- Phobos liest den globalen Skalar bei jeder `RulesClass_Addition` und den
  Typwert beim Lesen der Klasse. VERA20K löst die effektiven Regeln nach den
  Modus- und Kartenschichten auf und folgt damit seinem geschichteten
  Regelmodell. Eine spätere Schicht, die einen Wert setzt, erreicht beide;
  Schichten, die ihn nur wiederholen oder auslassen, behalten den effektiven
  Skalar. Der verbleibende Unterschied ist die Ebenenwiedergabe selbst, nicht
  die Gameplay-Formel.
- Der typbezogene Schlüssel wird nur in `[VehicleTypes]`-Abschnitten gelesen,
  entsprechend Phobos' `UnitTypeExt`; andere Familien behalten ihn ungesetzt,
  auch wenn eine gemeinsame Datei den Schlüssel wiederholt. Nur die Bewegungen
  Drive und Ship verwenden den Wert, daher bleibt der Regel-Leser einheitlich
  und es entsteht kein zusätzlicher Simulationszustand.
- Nicht endliche Werte sind keine dokumentierte Phobos-Eingabe. VERA20K lehnt
  sie ab und behält `0.75`, damit externe Daten keinen nicht endlichen
  Multiplikator in die deterministische Bewegungskette bringen.
