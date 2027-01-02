---
layout: default
title: "Optionale Phobos-Verbesserungen der Warhead-Animation"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Verbesserungen der Warhead-Animation

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest die Warhead-Animations-
schlüssel, wenn Phobos im Spiel aktiv ist: `[General] Phobos=yes` oder ein
Schlüssel in den Spieldaten. Ein Original-Spiel oder `[General] Phobos=no`
behält die ursprüngliche Auswahl und Platzierung einer einzelnen Animation.

In `rulesmd.ini`:

```ini
[General]
CreateAnimsOnZeroDamage=false      ; boolean, Fallback je WarheadType
Conventional.IgnoreUnits=false     ; boolean, Fallback je WarheadType

[AudioVisual]
WarheadAnimZAdjust=-15             ; integer, Fallback für AnimZAdjust

[Warhead]                          ; WarheadType
AnimList.PickRandom=false          ; boolean
AnimList.CreateAll=false           ; boolean
AnimList.CreationInterval=0        ; integer, >0 aktiviert das Gate
AnimList.ScatterMin=               ; float, Zellen; fehlt der Wert, bleibt der -1-Lepton-Sentinel
AnimList.ScatterMax=               ; float, Zellen; gleicher Sentinel
SplashList=                        ; Animationsliste; fehlt sie, gilt [CombatDamage] SplashList
SplashList.PickRandom=false        ; boolean
SplashList.CreateAll=false         ; boolean
SplashList.CreationInterval=0      ; integer, >0 aktiviert das Gate
SplashList.ScatterMin=             ; float, Zellen; fehlt der Wert, bleibt der -1-Lepton-Sentinel
SplashList.ScatterMax=             ; float, Zellen; gleicher Sentinel
CreateAnimsOnZeroDamage=           ; boolean; fehlt der Wert, gilt [General]
Conventional.IgnoreUnits=          ; boolean; fehlt der Wert, gilt [General]
PlayAnimAboveSurface=false         ; boolean
PlayAnimUnderground=true           ; boolean
AnimZAdjust=                       ; integer; fehlt der Wert, gilt [AudioVisual] WarheadAnimZAdjust
```

Fehlt `ScatterMin` oder `ScatterMax`, bleibt Phobos' Sentinel von `-1` Lepton
erhalten. Ist die andere Grenze gesetzt, enthält der native Zufallsbereich
diesen Sentinel; er wird nicht durch `0` ersetzt.

Die Schlüssel werden am Ende des WarheadType-Rumpfs gelesen. `SplashList=`
folgt Phobos' nullablem Vektor: Fehlt der Schlüssel oder steht `<default>`,
gilt die globale `[CombatDamage] SplashList`; ein vorhandener Wert ersetzt sie.
Beim Laden der Regeln werden seine Namen ohne Beachtung der Groß-/Kleinschreibung
gegen die endgültige geschichtete `[Animations]`-Registrierung abgeglichen, auf
die Schreibweise der Registrierung umgeschrieben und unbekannte oder leere Namen
verworfen; ein vorhandener Wert ohne registrierte Animation bleibt eine
vorhandene, leere Liste und fällt nicht zurück. Auch die globale
`[CombatDamage] SplashList` nutzt dieselbe geladene Benennung.

`select_with_context` besitzt die Auswahl:

- `CreateAnimsOnZeroDamage` lässt ein Geschoss mit 0 Schaden weiter zur
  Animationsauswahl gelangen; ohne den Schlüssel liefert 0 Schaden keine
  Animation.
- Eine Wasserzelle, ein `Conventional=yes`-Warhead und eine nicht strukturelle
  Brückenzelle verwenden die Splash-Liste. `SplashList.PickRandom` zieht einen
  Eintrag; sonst wählt das Schadensband den Eintrag, wie die globale
  Original-Liste. `Conventional.IgnoreUnits` sorgt dafür, dass die erste
  Marineeinheit der Bodenebene auf der Wasserzelle für diese Prüfung nicht mehr
  als Land zählt; ein Schiffstreffer verwendet dann die Splash-Liste statt der
  Land-`AnimList`.
- `AnimList.PickRandom` zieht einen Eintrag statt des Schadensbands. Anders als
  `EMEffect=yes` hindert es ein `Inviso=yes`-Geschoss nicht daran, ein bewegtes
  Ziel zu erfassen.
- `CreateAll` erweitert die betreffende Liste auf alle Einträge und ignoriert
  den ausgewählten Eintrag; eine erweiterte leere Liste erzeugt nichts.

`bullet_effects` besitzt die Konstruktion. Es hebt die Animation bei
`PlayAnimAboveSurface=yes` auf den Zellenboden, verwirft sie bei
`PlayAnimUnderground=no` unter dem Boden, wendet `AnimZAdjust` an (Fallback
`[AudioVisual] WarheadAnimZAdjust`; ein explizites `AnimZAdjust=0` ist nicht
ungesetzt — es überschreibt den globalen Wert mit null und verwendet das
art-eigene `ZAdjust` der Animation) und behandelt dann jeden Listeneintrag in
Phobos' Reihenfolge: zuerst die Koordinaten um `ScatterMin..ScatterMax` Zellen
streuen, dann die Animation konstruieren (der Konstruktor verbraucht den
Scenario-RNG für `RandomRate=`, Bouncer- und Meteor-Züge) und erst danach das
Besitzerhaus wählen (`SetAnimOwnerHouseKind`, einschließlich zufälliger
Besitzerzüge). Jeder `CreateAll`-Eintrag wiederholt diese Reihenfolge Streuen →
Konstruieren → Besitzer, sodass die Scenario-RNG-Sequenz mit Phobos
übereinstimmt. Sind beide Grenzen ungesetzt, streut ein `Inviso`-Geschoss 32
Lepton (0,125 Zelle) und jede andere Animation streut nicht. `CreationInterval`
steuert den
gesamten Tail vor jeder Listenerweiterung: Bei
einem positiven Intervall hält ein feuerndes Techno einen Zähler, den alle
intervallbehafteten Warheads dieses Technos teilen; ohne lebendes Techno gilt
ein Zähler je WarheadType. Ist der Zähler nicht positiv, wird er auf das
Intervall gesetzt und die Animation erzeugt; sonst wird er dekrementiert und
die Detonation übersprungen. Ein Intervall von 0 oder darunter erzeugt immer. Die
Zähler — einer pro feuerndem Techno, von seinen intervallbehafteten Warheads
geteilt, und einer je WarheadType ohne lebendes feuerndes Techno — werden mit
Objekt und Welt gespeichert und nach dem Laden fortgesetzt; ein älterer
Spielstand ohne sie beginnt bei null, sodass dort die erste
Intervall-Detonation erzeugt.

`CreateAll`, `Scatter*` und `CreationInterval` gelten für den
Bullet-Detonation-Tail, einschließlich `RadSiteWarhead.Detonate.Full` (Phobos'
`WarheadTypeExt::DetonateAt` erreicht `BulletExt::Detonate`). Andere
Explosionspfade (Bomben, Kisten, Superwaffen und Skriptexplosionen) erzeugen
weiterhin ihre einzelne Animation.

## Kompatibilitätshinweise

Der Schalter deckt nur diese Schlüssel ab; ausgeschaltet bleiben die
Original-Auswahl, die globale `[CombatDamage] SplashList` und die
Original-`Inviso`-Streuung erhalten. Eine leere `SplashList` mit
`SplashList.PickRandom=yes` verbraucht weiterhin den nativen Zug
`RandomRanged(0, -1)`, wie Phobos. Diese Funktion lädt keine Phobos-DLLs und
begründet keine vollständige Mod-Kompatibilität.
