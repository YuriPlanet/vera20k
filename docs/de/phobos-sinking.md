---
layout: default
title: "Optionale Phobos-Sinkregeln"
lang: de
---

# Optionale Phobos-Sinkregeln

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Schlüssel ersetzen das hartkodierte Tor, das entscheidet, ob ein sterbendes
Oberflächenfahrzeug sinkt, und den festen Fünf-Lepton-Schritt pro Frame. Sie
gehören zum Phobos-Kompatibilitätssatz: Der Code steckt in jedem Build und
schaltet sich aus den Spieldaten ein
([der Phobos-Schalter](phobos.md#the-phobos-switch)); jeder der Schlüssel
schaltet Phobos für das Spiel ein. Ist Phobos aus, spielt ein Fahrzeug das
Originaltor. Ist Phobos an und ist kein `Sinkable=`-Wert gesetzt, verwendet der
Hook dieselben Typprüfungen, aber den strikten Vergleich
`Weight > [General] ShipSinkingWeight`.

```ini
[General]
Sinkable=                 ; boolean, unset keeps the original/Phobos type gate
SinkSpeed=5               ; integer leptons per frame
Sinkable.SquidGrab=yes    ; boolean

[SOMEVEHICLE]             ; VehicleType
Sinkable=                 ; boolean, defaults to [General] Sinkable
SinkSpeed=                ; integer, defaults to [General] SinkSpeed
Sinkable.SquidGrab=       ; boolean, defaults to [General] Sinkable.SquidGrab
```

## Sinkable

Das Originaltor wird bei `0x00737DE2` gelesen: Eine Unit sinkt nur, wenn sie
`Naval=yes` ist, weder `Underwater=` noch `Organic=` hat,
`Weight >= [General] ShipSinkingWeight` erfüllt, auf einer Water-Zelle steht und
nicht gerade warping-in ist. Phobos ersetzt die ersten vier Typenprüfungen durch
`UnitTypeExt::Sinkable`; die Water-Zellen- und Warping-Prüfungen bleiben bei
`GoOtherChecks`. Phobos' eingebauter Fallback verwendet den strikten Vergleich
`Weight >`, daher explodiert ein Rumpf genau bei `ShipSinkingWeight`, wenn
Phobos an ist und kein Sink-Schlüssel gesetzt wurde; das Originaltor behält
`>=`, wenn Phobos aus ist.

`Sinkable=yes` lässt daher auch ein Nicht-Naval- oder zu leichtes Fahrzeug auf
Water die Sink-Lebensdauer betreten, während `Sinkable=no` selbst ein original
tiefgehendes Schiff durch `Death_Explosion` schickt. Der Wert pro Typ gewinnt
gegen `[General] Sinkable=`; sind beide unset, gilt bei Phobos an der strikte
`>`-Fallback und bei Phobos aus das Originaltor `>=`. Der Schlüssel wird wie in
Phobos' `UnitTypeExt` nur aus `VehicleTypes` gelesen.

## SinkSpeed

`SinkSpeed=` ist die Zahl der Leptonen, die der Rumpf pro Frame fällt. Phobos'
`UnitClass_Update_SinkSpeed`-Hook bei `0x007364DC` ersetzt die native
Fünf-Lepton-Subtraktion durch den Typwert; der Schlüssel pro Typ gewinnt gegen
`[General] SinkSpeed=`, dessen Standard 5 ist. Flugzeuge behalten den nativen
Fünf-Lepton-Aircraft-Sinkschritt, weil der Schlüssel zu `UnitTypeExt` gehört.
Ein negativer oder unbegrenzter Integer wird nicht geklemmt, passend zu Phobos'
`Valueable<int>`-Lesung.

## Sinkable.SquidGrab

Beim Giant-Squid-Cull (`0x00629C67`) setzt der Originalpfad `IsSinking=1`,
ruft `Destroyed(owner)` auf und betäubt das Opfer. `Sinkable.SquidGrab=no`
fügt stattdessen `Strength` als tödlichen `C4Warhead=`-Schaden zu, mit dem
Squid als Angreifer und dessen Haus als Schadenshaus. Der gewöhnliche
Todesempfänger entscheidet danach, ob das Opfer sinkt: `Sinkable=no` explodiert,
während `Sinkable=yes` auf Water weiterhin die Sink-Lebensdauer betritt. Der
Wert pro Typ defaultet auf `[General] Sinkable.SquidGrab=`, dessen Standard
`yes` ist. Nicht-Unit-Opfer behalten den Original-Cull-Block.

## Wo VERA20K es besitzt

- `rules/object_type.rs` — die drei nullbaren `VehicleType`-Felder.
- `rules/object_type/reader.rs` — liest sie nur für `VehicleTypes`.
- `rules/ruleset/general.rs` — die drei `[General]`-Werte und ihre Defaults.
- `rules/ruleset/config_hash.rs` — fügt einen Nicht-Default-Fingerabdruck der
  Sinkregeln hinzu, damit ein Online-Raum keine verschiedenen Werte mischt.
- `sim/combat/destruction_effects.rs` — `unit_sinks_on_death`, die Leiter pro
  Typ, dann global, dann Phobos-/Originaltor, gefolgt von den
  Water-/Warping-Prüfungen.
- `sim/world/sinking.rs` — der `SinkSpeed`-Schritt pro Frame für Units.
- `sim/combat/parasite_grapple.rs` — der SquidGrab-Tödlichschaden-Zweig und
  sein `C4Warhead`-Empfängeraufruf.

Quelle: die Hooks bei `0x00737DE2`, `0x007364DC` und `0x00629C67` in
`src/Ext/Unit/Hooks.cpp`; `UnitTypeExt::Sinkable`, `SinkSpeed` und
`Sinkable_SquidGrab` in `src/Ext/UnitType/Body.h`; und die `[General]`-Felder in
`src/Ext/Rules/Body.cpp`.

## Kompatibilitätshinweise

- `Sinkable=yes` lässt eine Einheit nicht auf einer Nicht-Water-Zelle oder
  während des Warping-in sinken; diese beiden Originalprüfungen bleiben nach
  der Überschreibung.
- `SinkSpeed` wird nicht geklemmt. Ein negativer Wert hebt den Rumpf an,
  statt ihn zu senken, wie Phobos' rohes `Valueable<int>`.
- Der Squid-Cull-Zweig nutzt `Strength=` des Opfertyps als Schaden und
  `C4Warhead=` genau wie Phobos; er fügt keine separate Schadensquelle und
  keinen zweiten Kill-Datensatz hinzu.
