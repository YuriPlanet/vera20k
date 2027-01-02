---
layout: default
title: "Gedankenkontroll-Verstärkungen, benutzerdefinierte Überlast und Umwandlungs-Reset"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Gedankenkontroll-Verstärkungen, benutzerdefinierte Überlast und Umwandlungs-Reset

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest die Schlüssel, wenn Phobos im
Spiel aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder ein Phobos-Schlüssel
in den Spieldaten). Ein Original-Spiel behält seine ursprüngliche Steuerkapazität,
Überlasttabellen und den Gedankenkontrollzustand nach einer Umwandlung.

## Reichweite, Steuergröße und Steuerlinien

In `rulesmd.ini`:

```ini
[General]
MindControl.IgnoreSize=yes         ; boolean, Standard yes
MindControlLink.VisibleToHouse=all ; none|owner|allies|team|enemies|all, Standard all
MultiMindControl.ReleaseVictim=no  ; boolean, Standard no
Convert.ResetMindControl=no        ; boolean, Standard no

[TechnoType]
MindControlRangeLimit=1.5          ; float Zellen, Standard 0; aktiv bei > 0
MindControl.IgnoreSize=             ; nullable boolean; fehlt -> [General]
MindControlSize=1                  ; integer, Standard 1
MindControlLink.VisibleToHouse=     ; nullable enum; fehlt -> [General]
MultiMindControl.ReleaseVictim=     ; nullable boolean; fehlt -> [General]
Convert.ResetMindControl=           ; nullable boolean; fehlt -> [General]

[Warhead]                           ; WarheadType
MindControl.Anim=                   ; nullable Animation; fehlt -> [CombatDamage] ControlledAnimationType
```

- Bei `MindControlRangeLimit > 0` prüft jede ferngesteuerte Einheit in der frühen
  Aktualisierung ihre Entfernung zum Controller (`ObjectClass::Distance_To`, ohne
  Höhenanteil) und wird freigegeben, sobald die Entfernung das Limit übersteigt.
  Nichtpositive Werte schalten die Prüfung ab.
- Bei `MindControl.IgnoreSize=no` zählt die Kapazität die Summe der
  `MindControlSize=`-Werte statt der Knoten. Ist der Controller voll, aber Freigabe
  erlaubt, gibt eine neue Übernahme die ältesten Opfer in Knotenreihenfolge frei, bis das
  neue Ziel passt.
- `MultiMindControl.ReleaseVictim=yes` lässt einen endlichen Controller das älteste Opfer
  vor der Überlast freigeben; `no` lehnt eine Übernahme ab, die nicht passt.
- Das Freigeben eines Opfers bei aktivem Phobos gibt es an sein ursprüngliches Haus
  zurück; ist dieses Haus bereits besiegt, geht es stattdessen an das Haus `Neutral`.
- `MindControlLink.VisibleToHouse=` bestimmt, welche Häuser die Steuerlinie sehen:
  `none`, `owner`/`self`, `allies`/`ally`, `team`, `enemies`/`enemy` oder `all`.
- `MindControl.Anim=` am Warhead überschreibt die Animation, die bei erfolgreicher
  Übernahme am Opfer angehängt wird. Fehlt der Wert oder steht `<default>`, gilt
  `[CombatDamage] ControlledAnimationType`.

## Benutzerdefinierte Gedankenkontroll-Überlast

```ini
[CombatDamage]
Overload.ParticleSysCount=5        ; integer, globaler Standard 5

[TechnoType]
Overload.Count=3,6,10,50           ; nullable int-Liste; <default> leert sie auf die globale Liste
Overload.Damage=0,50,100,500       ; nullable int-Liste; fehlt -> [CombatDamage] OverloadDamage
Overload.Frames=30,60,60,60        ; nullable int-Liste; fehlt -> [CombatDamage] OverloadFrames
Overload.DeathSound=               ; nullable Sound; none/<none> stumm, fehlt -> [AudioVisual] MasterMindOverloadDeathSound
Overload.ParticleSys=              ; nullable Partikelsystem; fehlt -> [CombatDamage] DefaultSparkSystem
Overload.ParticleSysCount=         ; nullable integer; fehlt -> [CombatDamage] Overload.ParticleSysCount
```

- `Overload.Count`, `Overload.Damage` und `Overload.Frames` sind indexgleiche Listen je
  Überlaststufe: Anzahl kontrollierter Einheiten, Schaden pro Tick und Tick-Abstand in
  Frames. `<default>` als vollständiger Wert löscht die Überschreibung des Typs, sodass die
  globalen Tabellen gelten; ungültige Einträge werden übersprungen.
- `Overload.DeathSound=` spielt beim ersten fälligen Überlast-Tick mit positivem Schaden;
  ein Tick mit aufgelöstem Schaden <= 0 setzt das Merkmal zurück, sodass ein späterer
  positiver Tick ihn erneut spielt. Ein explizites `none` oder `<none>` schaltet stumm,
  statt den globalen Sound zu erben.
- `Overload.ParticleSys=` wählt das bei Überlast erzeugte Partikelsystem,
  `Overload.ParticleSysCount=` dessen Anzahl. Jedes Partikelsystem verbraucht die zwei
  Richtungsziehungen des originalen Funken. Ein unbekannter Partikelsystemname fällt auf
  das Standardsystem zurück.
- Überlast-Countdown, Schadensverzögerung und das Flag „Todes-Sound gespielt“ bleiben im
  Speicherstand des Capture Managers erhalten.

## Gedankenkontrolle bei Umwandlung zurücksetzen

`Convert.ResetMindControl=` (`[General]` Standard `false`, pro Typ überschreibbar) wird
nach Abschluss der Umwandlung vom **vorherigen Typ** gelesen:

- Nach der Umwandlung werden die Waffen des Zieltyps (mit der aktuellen Veteranen-Stufe der
  Einheit) nach dem größten `Damage=` eines `MindControl=yes`-Warheads und nach
  `InfiniteMindControl=yes` durchsucht; dies und die Prüfung auf einen neuen Manager unten
  hängen nicht von diesem Schlüssel ab.
- Ein Zieltyp mit positiver Gedankenkontrollkapazität (`MindControl=yes`-Waffe mit
  `Damage > 0`), aber ohne Controller legt einen neuen Capture Manager an.
- Bei vorhandenem Manager entscheidet `Convert.ResetMindControl=` des vorherigen Typs, ob
  er zurückgesetzt wird: Ist der Schlüssel aus, bleibt der vorhandene Manager unverändert.
  Ist er aktiv, gibt ein Zieltyp ohne positive Kapazität alle Opfer frei und entfernt den
  Manager. Andernfalls gibt ein endlicher Manager Knoten ab dem Index des neuen Limits
  neueste zuerst frei, wenn die effektive kontrollierte Anzahl des Zieltyps (bei
  `IgnoreSize=no` die Summe der Opfergrößen) das Limit überschreitet, und aktualisiert danach
  Limit und Unendlich-Flag; ein unendlicher Manager behält seine Opfer und aktualisiert nur
  diese Werte.

## Kompatibilitätshinweise

- `MindControl.Anim=` und `Overload.ParticleSys=` lösen Namen gegen die geladenen
  Animations- und Partikelsystemtypen auf; unbekannte Namen fallen jeweils auf die globale
  Steueranimation und das Standard-Funkensystem zurück, und ein unbekannter Name in einer
  späteren Schicht überschreibt einen früher gültigen Namen, statt ihn zu behalten.
- `MindControlRangeLimit=` verwendet die ursprüngliche zweidimensionale Bodenentfernung
  wie Phobos, ohne Höhenanteil.