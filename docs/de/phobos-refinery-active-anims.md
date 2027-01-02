---
layout: default
title: "Optionale aktive Animationen der Phobos-Raffinerie"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale aktive Animationen der Phobos-Raffinerie

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Eine Raffinerie zeigt normalerweise genau eine `ActiveAnim` für ihre Lagerstufe; dieser Schlüssel lässt sie stattdessen den gewöhnlichen Gebäudesatz verwenden. Er ist ein BuildingType-ART-Schlüssel und steht in `artmd.ini`:

```ini
[REFN]                              ; artmd.ini, BuildingType
Refinery.UseNormalActiveAnim=false  ; boolescher Wert
```

Das Original wählt die Raffinerieanimation nach dem gespeicherten Erz: Bei `0x445FE4` (innerhalb von `BuildingClass::OnConstructionComplete @ 0x00445F80`) teilt es den Gesamtspeicher durch `Storage=` und öffnet `ActiveAnim`..`ActiveAnimFour` für diese Stufe; `0x450DAA` (`BuildingClass::UpdateAnimations @ 0x00450CBD`) tauscht den Slot bei jeder Stufenänderung. Andere Gebäude füllen stattdessen `IdleAnim` und alle vier `ActiveAnim`-Slots gleichzeitig (`0x446183`).

Mit dem Schlüssel springen beide Phobos-Hooks am Raffinerieblock vorbei — `0x445FE4` nach `0x446183` und `0x450DAA` nach `0x450F9E` —, sodass eine Raffinerie wie jedes andere Gebäude öffnet und Änderungen am Lagerbestand die Animations-Slots nicht mehr berühren.

Der Schlüssel wird beim Laden der Regeln aus dem BuildingType-ART gelesen. Er ist der eigene Schalter dieser Funktion: Das Spiel erreicht die gewöhnlichen Slots, sobald der Schlüssel vorhanden ist, unabhängig von einem anderen Phobos-Schlüssel oder `[General] Phobos=yes`. Andere Phobos-Funktionen folgen weiterhin dem Phobos-Schalter.

## Wo VERA20K es besitzt

- `rules/art_data.rs` — der BuildingType-ART-Read, Standard false.
- `rules/object_type` — das aus dem installierten ART projizierte Typ-Flag.
- `sim/building_art.rs` — die Eröffnungsfüllung: Die Raffinerie nimmt die gewöhnlichen `IdleAnim`/`ActiveAnim`-Slots.
- `sim/building_art_storage.rs` — Lagerbestandsaktualisierungen überspringen den Stufentausch.
- `rules/ruleset/config_hash.rs` — die Typ-Flags gehen in die Gebäude-Slot-Konfiguration ein.

## Kompatibilitätshinweise

- Ein Speicherstand mit dem Schlüssel, der mit ART ohne diesen Schlüssel geöffnet wird, behält seine gespeicherten Animations-Slots; die nächste Lagerbestandsaktualisierung nimmt den nativen Stufentausch wieder auf.
