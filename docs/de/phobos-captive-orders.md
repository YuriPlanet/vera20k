---
layout: default
title: "Phobos: Befehle einer übernommenen Einheit"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos: Befehle einer übernommenen Einheit

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Mit [eingeschaltetem Phobos](phobos.md#the-phobos-switch) setzt eine per
Gedankenkontrolle übernommene Einheit ihre Angriffsbewegung sofort für ihren
neuen Besitzer fort. Sie fährt zu der Stelle, die ihr alter Besitzer gewählt
hat, und kann sich so von der Einheit entfernen, die sie kontrolliert; ein neuer
Befehl ändert das. Einen Schlüssel dafür gibt es nicht.

Im Original und ohne Phobos hält sie zuerst an. Wurde sie im Gefecht übernommen,
merkt sie sich die Angriffsbewegung: Sie setzt sie fort, sobald sie ein weiteres
Ziel bekämpft hat, oft einen ihrer früheren Verbündeten. Ohne ein solches Ziel
bleibt sie dort stehen, wo sie übernommen wurde.

Beide wechseln den Besitzer auf dieselbe Weise: Eine Bewegung, ein Angriff und
eine Gebietswache enden, eine Angriffsbewegung kann weitergehen. `CaptureUnit`
des Originals (`0x00471D40`) setzt die Befehle danach auf Guard zurück
(`0x00471EA5`). Phobos ersetzt diese Funktion (Hook `0x471D40`,
`src/Ext/CaptureManager/Body.cpp`, Phobos 0.4.0.2) und setzt nichts zurück.

Ein Computerspieler entscheidet danach weiterhin, was mit der Einheit geschieht.
Die Übernahme im [RA2-Modus](ra2-mode.md) hat ihren eigenen Guard-Befehl und
bleibt unverändert.

## Zuständige Stellen in VERA20K

- `rules/ruleset/lookup.rs` — `captive_keeps_orders`.
- `sim/capture_manager.rs` — `capture_unit_with_ring`.
