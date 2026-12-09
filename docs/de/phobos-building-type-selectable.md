---
layout: default
title: "Optionale Phobos-Typauswahl für Gebäude"
lang: de
---

# Optionale Phobos-Typauswahl für Gebäude

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Phobos-Merkmal ist in jedem Build enthalten. Mit `[General] BuildingTypeSelectable=yes` wählt die Typauswahl Gebäude aus, die die Retail-ID-Übereinstimmung ablehnt, in einem Spiel, in dem Phobos und Ares laufen ([Ares](ares.md)), wie es ein ausgewählter Mod mit `ares.mix` erreicht. VERA liest den Schlüssel in jedem Build, lässt ihn aber nur wirken, wenn beide Schalter an sind.

```ini
[General]                       ; rulesmd.ini
BuildingTypeSelectable=false    ; boolean, default no
```

Wenn der Schalter eingeschaltet ist, wählt ein zweiter T-Druck (oder die TypeSelect-Schaltfläche der Seitenleiste) bei ausgewähltem Gebäude jedes Gebäude dieses Typs aus, das der lokale Spieler besitzt, zuerst auf dem Bildschirm und auf der Karte, wenn auf dem Bildschirm keine weiteren Gebäude vorhanden sind.

## Native Seite

Die ID-Übereinstimmung der Typauswahl (`0x00732C30`) lässt ein Objekt eines aufgelisteten Typs zu, wenn sein virtuelles CanBeSelectedNow (vt+0x13C) mit „true“ antwortet, oder, für ein Gebäude, wenn sein Typ `UndeploysInto=` (`0x00732C61..0x00732C83`) hat. CanBeSelectedNow (`0x00459C00`) eines Gebäudes fragt zuerst `0x00465D40` ab, was nur für einen 1x1-Typ mit `UndeploysInto=` als wahr antwortet (Phobos nennt ihn `Is1x1AndUndeployable`), und dann prüft die TechnoClass bei `0x006FC030`. Beide Zweige benötigen `UndeploysInto=`, daher wählt ein unveränderter Spieltyp nur Gebäude aus, die nicht mehr eingesetzt werden, wie z. B. einen Bauhof; ein `GAPOWR` ist niemals ein Samen.

Der `BuildingClass_Is1x1AndUndeployable_BuildingMassSelectable`-Hook von Phobos bei `0x00465D40` sorgt dafür, dass die Antwort wahr ist, während der ID-Abgleich ausgeführt wird und `[General] BuildingTypeSelectable` gesetzt ist, sodass CanBeSelectedNow jedes Gebäude zulässt, das seine TechnoClass-Prüfungen besteht. Der Hook kehrt sofort zurück, wenn Ares nicht geladen ist (`AresHelper::CanUseAres`), da beide dieselbe Region patchen, sodass VERA den Schalter in jedem Build liest, ihn aber erst wirken lässt, wenn Phobos und Ares laufen.

Die Arbeitsmethode im Original – halten Sie die zweite T-Taste gedrückt und klicken Sie auf das Gebäude – führt nie den ID-Abgleich durch, weshalb er bereits Gebäude erreicht hat; das Tippen und die Seitenleistenschaltfläche führen beide `UICommands_TypeSelect` aus, das ist der Pfad, den der Hook patcht.

## Wo VERA20K es besitzt

- `rules/ruleset/general.rs` - `GeneralRules::building_type_selectable`, der
  Phobos-Schlüssel und sein Standardwert.
- `rules/ruleset/country_side.rs` - `RuleSet::structure_type_selectable`, das
  Zulassungsprädikat: der Retail-Test `UndeploysInto=` oder jedes Gebäude mit
  eingeschaltetem Schalter, Ares und Phobos.
- `app/input/entity_pick.rs` - `type_select_candidates` fragt das Prädikat nach einer Struktur anstelle des hartcodierten `UndeploysInto`-Tests. Sowohl Aufrufer des Taps (der T-Taste und der TypeSelect-Schaltfläche der Seitenleiste) als auch der kartenweiten Bühne durchlaufen ihn.

## Reste

- Wenn der Schalter aktiviert ist, wendet natives CanBeSelectedNow weiterhin seine TechnoClass-Prüfungen (`0x006FC030`) auf jedes Gebäude an; VERA nimmt jedes Gebäude dieser Art auf. Auslöser: Ein Gebäude, das diese Prüfungen ablehnt, während der Schalter eingeschaltet ist; Wirkung: Es schließt sich der Typauswahl an; selten, nur Präsentation.
- Der gehaltene T-Klick und der T-gehaltene Bandzug erreichen Gebäude, ohne überhaupt nach dem Prädikat zu fragen, und diese Taste ändert daran nichts. Ihr Zugang ist die gewöhnliche Typgruppe, daher wird der Schalter nur auf der Schaltfläche „Tippen“ und „Seitenleiste“ angezeigt.
