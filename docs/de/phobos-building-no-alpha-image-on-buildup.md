---
layout: default
title: "Optionales Phobos ohne AlphaImage während des Aufbaus"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos ohne AlphaImage während des Aufbaus

Solange ein Gebäude noch im Bau ist und seine Aufbauanimation läuft, zeichnet
das Original weiterhin sein `AlphaImage` (meist ein Leuchten oder eine
Überlagerung). Phobos kann es für diesen Zeitraum ausblenden, global oder pro
Gebäudetyp:

```ini
[AudioVisual]
NoAlphaImageOnBuildup=no      ; Boolean, globaler Standard false

[GAPOWR]                      ; rulesmd.ini, BuildingType
NoAlphaImageOnBuildup=yes     ; Boolean, Override pro Typ
```

Phobos markiert ein Gebäude in `ObjectClass_AI_UpdateAlphaShape` (Hook
`0x5F3E78`) als inaktiv, wenn `NoAlphaImageOnBuildup` wahr ist und seine aktuelle
Mission `Mission::Construction` lautet: Das vorhandene `AlphaShapeClass` wird
gelöscht und in diesem Frame kein neues erzeugt. Verlässt das Gebäude die
Construction, kehren die normalen Strom-/Limbo-Prüfungen und das Zeichnen
zurück. Der `ObjectClass::Place`-Hook `0x5F5045` überspringt außerdem die
ursprüngliche AlphaShape-Erzeugung beim Platzieren. Ein nicht gesetzter Typwert
fällt auf `RulesExt::Global()->NoAlphaImageOnBuildup` zurück.

Der Schlüssel ist ein Phobos-Regellesevorgang; allein geschrieben wählt er
Phobos für diese Partie. `[General] Phobos=no`, Phobos auf Off oder ein
abgeschalteter Hauptschalter lassen das Originalverhalten bestehen
(siehe [Phobos-Übersicht](phobos.md)). Er wirkt auf Ares' `AlphaShape`; ohne
Ares gibt es keine solche Overlay-Ebene zum Ausblenden. Wie Phobos'
`BuildingTypeExt` liest ihn nur eine `BuildingType`-Sektion; derselbe
Schlüssel in einer Einheiten- oder Infanteriesektion ist wirkungslos und wählt
Phobos nicht.

## Wo VERA20K dies hält

- `rules/ruleset/general.rs` — der globale `[AudioVisual]`-Wert, Standard false.
- `rules/object_type` — der nur für Gebäude gelesene `Nullable<bool>`-Override.
- `sim/world/alpha_shape.rs` — der Zeichenfilter; während der
  Construction-Mission und bei aktivem Typ-/Globalwert wird die AlphaShape
  übersprungen. Die Prüfung verlangt außerdem `RuleSet::phobos()`.
- `sim/world/no_alpha_buildup_tests.rs` — Tests für Ausblenden im Aufbau,
  Rückkehr bei Guard, einen falschen Typ-Override und `Phobos=no`, das das
  Zeichnen behält.

## Restabweichungen

- VERA verwirft die Form beim Zeichnen, behält aber den Formdatensatz; Phobos
  löscht die AlphaShape im inaktiven Zustand. Nach dem Aufbau verwendet VERA im
  **ersten Frame** die vorhandene Form wieder, während Phobos sie im nächsten
  UpdateAlphaShape-Durchlauf neu erzeugt. Das sichtbare Ergebnis ist gleich;
  Ressourcen- und Dirty-Rectangle-Registrierung unterscheiden sich.
- Nur die Zeichensichtbarkeit ist umgesetzt; die ursprüngliche `Place`-Erzeugung
  findet weiterhin statt, daher weicht die Ressourcenlebensdauer leicht vom
  nativen Hook ab.
