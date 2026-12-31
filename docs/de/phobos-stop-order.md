---
layout: default
title: "Phobos: Stopp-Befehl"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos: Stopp-Befehl

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Mit [eingeschaltetem Phobos](phobos.md#the-phobos-switch) folgt die Stopp-Taste
der Überarbeitung von Phobos. Einen eigenen Schlüssel gibt es nicht; ohne Phobos
bleibt Stopp wie im Original.

- **Angriffsbewegung.** Stopp beendet sie. Im Original fährt eine im Gefecht
  gestoppte Einheit danach weiter zum Ziel ihrer Angriffsbewegung.
- **Bewachtes Gebiet.** Eine Einheit, die ein Gebiet bewachen soll, gibt ihren
  Posten auf und bewacht die Stelle, an der sie hält, statt zurückzufahren. Ein
  Typ mit `DefaultToGuardArea=yes`, etwa ein Hund, ein Brute, eine Terrordrohne,
  eine Chaos-Drohne oder ein Riesenkrake, bewacht weiter ein Gebiet, nun um die
  Stelle, an der er hält.
- **Entfaltungswaffe.** Ein Fahrzeug, das seine Entfaltungswaffe immer wieder
  abfeuert, etwa eine entfaltete Chaos-Drohne, hört damit auf und geht auf
  Wache. Im Original verliert es nur sein Ziel und feuert erneut.
- **Warten auf Einlass.** Eine Einheit, die vor einem Gebäude wartet, bis sie an
  der Reihe ist, fährt nach Stopp nicht mehr hinein.
- **Tiefer Boden hinter einer Klippe.** Das Original ignoriert Stopp für eine
  Einheit, deren flache Zelle hinter höherem Gelände gezeichnet wird. Jetzt
  lässt sie ihr Ziel los; eine Bewegung läuft trotzdem zu Ende. Ein
  Flieger über solchem Boden hält wie überall sonst.
- **Jumpjets.** Einer, der mehr als eine Zelle von seinem Ziel entfernt ist,
  hält in der nächsten Zelle vor ihm, statt zur Zelle unter ihm umzukehren. Ein
  näherer kommt an seinem Ziel zum Stehen.
- **Flugzeuge.** Ein leeres Flugzeug auf dem Weg zu seinem Landeplatz behält den
  Platz und fliegt weiter. Ein Flugzeug mit `AirportBound=yes` und Munition lässt sein
  Ziel los und fliegt sofort heim, statt in der Luft zu warten. Ein anderes
  Flugzeug mit Munition hält wie ein Jumpjet in der nächsten Zelle vor ihm. Ein
  Flugzeug, das mit
  [`ExtendedAircraftMissions=yes`](phobos-extended-aircraft-missions.md) ein
  Gebiet bewacht, gibt es auf, statt dorthin zurückzufliegen.

Ein auf seinem Landeplatz stehendes Flugzeug behält ihn beim Stopp auch unter
[Fix Original Gameplay Bugs](original-bug-fixes.md).

Quelle (Phobos develop `cd63bf031f`): `EventClass_RespondToEvent_Stop`, Hook
`0x4C75DA`, und der Patch `0x4C752A` nach `0x4C757D`
(`src/Misc/Hooks.BugFixes.cpp`), anstelle von `0x004C75DA..0x004C7629` des
Originals; `EventClass_Execute_StopCommand`, Hook `0x4C7512`
(`src/Ext/Techno/Hooks.Misc.cpp`). Phobos 0.4.0.2 ließ einem Flugzeug beim Stopp
seinen bewachten Ort.

## Zuständige Stellen in VERA20K

- `rules/ruleset/lookup.rs` — `phobos_stop`.
- `sim/world/world_commands/stop.rs` — Entfaltungswaffe, Ziel, Posten und
  Fahrtziel;
  `world_commands.rs` behält die gemeinsamen Teile.
