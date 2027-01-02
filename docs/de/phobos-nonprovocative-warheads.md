---
layout: default
title: "Nonprovocative-Warheads"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Nonprovocative-Warheads

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest den Schlüssel, wenn
Phobos im Spiel aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder
ein Phobos-Schlüssel in den Spieldaten). Ein Original-Spiel behält Alarme und
Reaktionen.

In `rulesmd.ini`:

```ini
[Warhead]                          ; WarheadType
Nonprovocative=false               ; boolean
```

Mit `Nonprovocative=yes` lösen Treffer dieses Warheads keine Reaktionen mehr aus:

- Schaden an Basisgebäuden löst kein `RespondToBaseAttack` aus; KI-Spieler
  entsenden daher keine Verteidigungsreaktion auf Angriffe auf Basisgebäude
  oder `ToProtect=true`-Technos.
- Ein getroffenes Gebäude sendet keinen Unter-Beschuss-Ping/EVA-Hinweis und
  hängt keine Angreifer-Markierung an; seine gewöhnlichen Trefferreaktionen
  laufen weiter.
- Ein getroffenes geschütztes Techno sendet keine EVA-Warnung; ein Erntehelfer
  unter Beschuss erzeugt keinen Warnsound/EVA-Hinweis, und es entsteht kein
  TeamReport oder `Whiner=true`-Teamreport.
- Die native Vergeltungsentscheidung liefert false; ein getroffenes Techno
  vergilt daher nicht automatisch.
- Ein überlebendes Objekt löst keine `attacked`-Triggerereignisse aus (6/44;
  mit Ares zusätzlich die Ares-Angriffsereignisse 84/83); Kill-, Destroy- und
  Trigger für tatsächlichen Schaden laufen weiter.

Der Schaden selbst bleibt unverändert: Lebensverlust, Tod und Trigger, die
tatsächlichen Schaden prüfen, laufen normal. Der Warhead unterdrückt nur
Alarme, KI-Verteidigungsreaktionen, Reports, `attacked`-Triggerereignisse und
automatische Vergeltung. Manuelle Befehle und Skriptangriffe funktionieren
weiter.

## Hinweise

Ares-EMP-Warnungen werden absichtlich nicht unterdrückt (Phobos unterdrückt sie
ebenfalls nicht). VERA20K hat keinen CombatAlert-Pfad zu unterdrücken. Auch der
`ShieldClass::ResponseAttack`-Pfad ist unterdrückt: Ein vom Schild absorbiertes
Paket eines `Nonprovocative=yes`-Sprengkopfs löst keine Gebäude- oder
Erztransporter-Meldung aus.