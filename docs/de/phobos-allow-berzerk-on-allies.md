---
layout: default
title: "Berserk auf Verbündete"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Berserk auf Verbündete

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest den Schlüssel, wenn
Phobos im Spiel aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder
ein Phobos-Schlüssel in den Spieldaten). Ein Original-Spiel behält die Immunität
verbündeter Einheiten gegen `Psychedelic=yes`.

In `rulesmd.ini`:

```ini
[CombatDamage]
AllowBerzerkOnAllies=false         ; boolean
```

Mit `AllowBerzerkOnAllies=yes` kann ein `Psychedelic=yes`-Warhead verbündete
Einheiten in Berserk versetzen, statt abgelehnt zu werden, weil das Haus der
Quelle mit dem Haus des Ziels verbündet ist. Gebäude bleiben gegen diesen
Gedankeneffekt immun, und ein gegen Psionik immunes Ziel wird weiter abgelehnt.

Die Ziel-Flags des Warheads gelten weiter: `AffectsAllies=no` lehnt verbündete
Ziele weiterhin ab; der Schalter erlaubt Berserk auf Verbündete also nur bei
Warheads, die verbündete Treffer ohnehin zulassen. Sind Phobos und Ares
gleichzeitig aktiv, wird für `Psychedelic=yes`-Warheads die
Ares-Hauszielprüfung (`CanTargetHouse`) übersprungen, wie in Phobos'
Ares-Kompatibilitäts-Hook; ohne Ares gibt es diese Prüfung nicht.

Der Schalter betrifft nur das Berserk-Gate für `Psychedelic=yes`: Er lässt
andere Mind-Control-Warheads nicht auf Verbündete wirken, und das
ursprüngliche `AffectsAllies=no`, Psionik-Immunität sowie Gebäudeimmunität
lehnen das Ziel weiterhin ab. Da die oben beschriebene Ares-Prüfung
(`CanTargetHouse`) übersprungen wird, kann auch Ares' eigenes
`AffectsOwner=no` einen `Psychedelic=yes`-Warhead nicht ablehnen, solange
Phobos aktiv ist.

Der Schlüssel ist ein Boolean mit Standardwert `false`. Mit ausgeschaltetem
Phobos oder beim Standardwert bleibt die ursprüngliche Ablehnung verbündeter
Ziele bestehen. Sein von der Vorgabe abweichender Wert geht in den
Mehrspieler-Regel-Digest ein.