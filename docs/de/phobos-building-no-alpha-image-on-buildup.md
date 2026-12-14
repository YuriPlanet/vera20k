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
- `sim/world/alpha_shape.rs` — `alpha_shape_withheld` liefert während der
  Construction bei aktivem Typ-/Globalwert withheld, sodass
  `update_alpha_shape` die vorhandene Form löscht und in diesem Frame keine
  erzeugt; `unlimbo_alpha_shape` überspringt die Erzeugung beim Platzieren.
  Die Prüfung verlangt außerdem `RuleSet::phobos()`.
- `sim/world/no_alpha_buildup_tests.rs` — Tests für das Überspringen beim
  Platzieren, Löschen im Aufbau, Neuerzeugen bei Guard, einen falschen
  Typ-Override und `Phobos=no`, das die Form behält.
