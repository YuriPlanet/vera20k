---
layout: default
title: "KI-Massen-Team-Phase"
lang: de
---

# Teamprüfungen sind pro Haus versetzt, und hundert Häuser warten ewig

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Eine VERA-Option, standardmäßig aus. Ist sie aus, starten Computergegner ihre
Teamprüfung wie im Originalspiel neu.

```ini
[General]
AIMassTeamPhase=yes   ; default no
```

Die `rulesmd.ini` eines Mods oder eine Karte kann sie setzen. In einem
Online-Spiel braucht jeder Spieler dieselben Regeln, was die
Regelkompatibilitätsprüfung vergleicht.

## Was das Original tut

`HouseClass::SetDifficulty` (`0x004F6EC0`) startet den
Team-Erstellungs-Timer des Hauses neu beim aktuellen Frame plus

```text
TeamDelays[difficulty] + 175 * HouseIndex
```

Frames (`0x004F7102..0x004F712D`). Die Phase existiert, damit die Computer eines
Acht-Spieler-Spiels nicht alle im selben Frame ihre Teamprüfung neu starten:
Mit den Retail-Werten `[General] TeamDelays=2000,2500,3500`, zuerst den
schwersten gelesen, liegt die erste Prüfung von Brutal-Haus 1 bei 2.175
Frames, die von Haus 7 bei 3.225.

Das ist für acht Sitze in Ordnung. Für eine Massen-Skirmish-Karte ist es das
nicht. VERA20k zählt Team-Timer in nativen Logik-Frames, 15 pro Sekunde
(`RA2_LOGIC_FRAMES_PER_SECOND`), also bedeutet eine Karte mit 120
Computerhäusern (Indizes 0–119):

| Hausindex | Erste Teamprüfung, Brutal |
| --- | --- |
| 1 | 2.175 Frames, etwa 2,4 Minuten |
| 40 | 9.000 Frames, 10 Minuten |
| 80 | 16.000 Frames, etwa 18 Minuten |
| 119 | 22.825 Frames, etwa 25 Minuten |

Sonst wird nichts am Haus verzögert. Gebäude entstehen weiter, weil der
AI-Aktivierungsschritt des Updates das Produktions-Latch aus `CurrentIQ` setzt
(`update_ai_activation`); Kampfeinheiten kommen aus Teams, die nur die
Teamprüfung erzeugt. Ein Team der letzten Sitze baut daher eine Basis und
greift die ersten zwanzig Minuten oder länger nicht an — das wirkt wie „die
anderen Teams sind kaputt“, nicht wie „sie warten auf ihre Runde“.

## Was die Option ändert

- **Die Phase läuft um.** Mit der Option verwendet die Phase die acht
  Retail-Sitzphasen erneut:

  ```text
  TeamDelays[difficulty] + 175 * (HouseIndex % 8)
  ```

  Häuser 0 bis 7 behalten ihre exakten Retail-Verzögerungen, ein normales
  Acht-Spieler-Spiel bleibt also unverändert. Haus 8 startet mit Haus 0 neu,
  Haus 119 mit Haus 7, und die acht Phasen verteilen die Prüfungen weiterhin,
  statt alle Häuser auf einen Frame zu legen.

- **Sonst bewegt sich nichts.** `TeamDelays=` selbst bleibt unangetastet, die
  Phase ist nur ein Offset, und die späteren Neustarts des Timers
  (`update_team_creation` nutzt `TeamDelays` allein) sind unberührt.
- **Kommandanten behalten sie.** Das `TeamDelayPercent=` eines Kommandanten
  ([Kommandanten-Persönlichkeiten](../en/ini-commander-personalities.md))
  taktet die erste Prüfung mit derselben umlaufenden Phase neu.

Nur die erste Prüfung ändert sich. Danach startet jedes Haus mit
`TeamDelays[difficulty]` neu, die Umlaufphase entfernt also eine einmalige
Wartezeit, keine Rate. Ein Computer, der [VERA AI](../en/vera-ai.md) spielt,
startet mit VERA AIs eigenem `TeamDelays` neu, mit derselben Phase.
