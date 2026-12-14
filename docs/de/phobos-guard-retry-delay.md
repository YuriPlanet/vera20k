---
layout: default
title: "Wiederholungsverzögerung bewaffneter Gebäude auf Wache"
lang: de
---

# Wiederholungsverzögerung bewaffneter Gebäude auf Wache

Zwei optionale Schlüssel ersetzen die native Verzögerung, die ein bewaffnetes Gebäude vor der nächsten Prüfung auf einen Angriff abwartet. `[General] BuildingGuardRetryDelay=` legt die globale Verzögerung fest, und `[BuildingType] GuardRetryDelay=` überschreibt sie für einen Typ. Beide werden in Frames gelesen und akzeptieren einen einzelnen Integer oder zwei durch Kommas getrennte Integer für einen inklusiven Bereich. Sie sind in jedem Build enthalten: Regeln, Modus oder Karte mit einem der Schlüssel schalten Phobos für dieses Spiel ein ([der Phobos-Schalter](phobos.md#the-phobos-switch)).

```ini
[General]
BuildingGuardRetryDelay=10,20  ; Frames, Standard nicht gesetzt (native AARate-Verzögerung)
[BuildingType]
GuardRetryDelay=7              ; Frames, Standard nicht gesetzt (erbt [General])
```

Ohne einen der Schlüssel behalten bewaffnete Gebäude die native Verzögerung aus `[Guard] AARate`: `AARate * 900` plus einen Scenario-`Random(0, 2)`-Wurf. Das gilt für gewöhnliche bewaffnete Gebäude und für besetzte Gebäude: Der bewaffnete Zweig läuft, wenn das Gebäude eine Waffe hat, keine EMP-Kanone ist, keine leere Besatzung hat und sein `Mission_Guard` kein Ziel an `Mission_Attack` weiterzugeben hat. Ein Typ-Schlüssel gewinnt gegen den globalen Schlüssel. Ein Einzelwert beantwortet die Wiederholung direkt und zieht keine Zufallszahl; ein Zwei-Wert-Bereich zieht einen inklusiven Scenario-RNG-Wert zwischen den beiden Frames. `<default>`, `none` oder `<none>` löscht den Schlüssel auf den geerbten Wert zurück; ein leerer Wert oder jede andere nicht parsebare Schreibweise behält den vorherigen Wert. Der Schlüssel gilt nur für BuildingType.

`Phobos=no` lässt beide Schlüssel ruhen: Der native bewaffnete Zweig behält `AARate` und seinen `Random(0, 2)`-Wurf. Mit Phobos an und ohne einen der Schlüssel bleibt auch der native Pfad unverändert.

Quelle: Phobos' `HandleArmedBuildingGuard` (`src/Ext/Building/Hooks.cpp:1278`) beantwortet die bewaffnete Rückkehr vor dem nativen Rumpf: `BuildingTypeExt::GuardRetryDelay` des Typs ist ein `Nullable<PartialVector2D<int>>`, das globale `RulesExt::Global()->BuildingGuardRetryDelay` ist der Fallback, und `GeneralUtils::GetRangedRandomOrSingleValue` gibt bei einem Einzelwert `X` direkt zurück oder zieht bei einem Bereich `RandomRanged(X, Y)` (`src/Utilities/GeneralUtils.cpp:61`). Hook `0x4496FB` (`BuildingClass_Mission_Guard_Armed`) überspringt den nativen Rumpf `ftol(AARate * 900) + ScenarioClass::Instance->Random(0, 2)`. Der Typ-Schlüssel wird in `src/Ext/BuildingType/Body.cpp:258` gelesen, der globale in `src/Ext/Rules/Body.cpp:579`.

## Zuständigkeit in VERA20K

- `rules/ini_value.rs` — `read_phobos_nullable_partial_int_pair`: Lösch-Token von `Nullable<PartialVector2D<int>>` und der direkte Scan zweier Integer.
- `rules/object_type.rs` — das Feld `guard_retry_delay` je Typ und sein Accessor `guard_retry_delay()`, nur für BuildingType gelesen.
- `rules/object_type/reader.rs` — der BuildingType-Lesevorgang `GuardRetryDelay=` im Phobos-Bereich.
- `rules/phobos_globals.rs` — `[General] BuildingGuardRetryDelay=` und sein nicht gesetzter Konstruktor-Standard.
- `rules/ruleset/config_hash.rs` — gesetzte Werte erhalten einen eigenen Digest-Block, sodass ein Spiel ohne einen der Schlüssel die alten Phobos- und Stock-Digests behält.
- `sim/world/techno_ai/building_missions.rs` — die Rückkehr des bewaffneten `mission_guard`: Typ-Schlüssel, dann globaler Schlüssel, dann der native `AARate`-Pfad.

## Abweichungen

- Der bewaffnete Phobos-Zweig prüft vor der Verzögerung außerdem `pThis->FirstActiveSWIdx() >= 0`. VERA20K hat die EMP-, Leerbesatzungs- und Zielprüfungen, aber keine Prüfung des aktiven Superwaffen-Index; ein Gebäude mit aktivem Superwaffen-Index behält die bestehende VERA20K-Entscheidung. Auslöser: ein bewaffnetes Gebäude mit aktivem Superwaffen-Index; native Gebäudedaten lösen ihn auf diesem Pfad nicht aus.
