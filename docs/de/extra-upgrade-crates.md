---
layout: default
title: "Zusätzliche Upgrade-Kisten"
lang: de
---

# Zusätzliche Upgrade-Kisten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Die Retail-Regeln geben den Kisten Explosion, Napalm, Gas und Tiberium ein Gewicht
von 0, daher wählt ein zufälliger Kistenwurf sie nie. Mit Zusätzlichen
Upgrade-Kisten belegen diese vier Slots vier weitere Upgrade-Kisten, jede mit dem
Gewicht der Feuerkraft-Kiste:

- **Reichweite**: +25 % Waffenreichweite pro Kiste.
- **Feuerrate**: +25 % Feuerrate pro Kiste.
- **HP**: +50 % Trefferpunkte pro Kiste (erlittener Schaden wird wie bei der
  Panzer-Kiste geteilt).
- **Heilung**: heilt alle 45 Frames 2 % der Strength der Einheit pro Kiste,
  mindestens 1 Trefferpunkt.

Ohne Upgrade-Kisten-Limit nimmt eine Einheit jede davon einmal; mit Limit so oft,
wie es das Limit erlaubt, wie die regulären Upgrades. Reichweite und Feuerrate
gehen nur an Einheiten mit einer Waffe. HP und Heilung nutzen die Zeile der
Panzer-Kiste, Reichweite und Feuerrate die der Feuerkraft-Kiste.

Die Upgrades wirken auch aus einem Gebäude oder Transporter: Eine Besatzung
reicht so weit wie ihr bester Reichweiten-Insasse und feuert mit Feuerrate und
Feuerkraft des feuernden Insassen; Insassen und Passagiere heilen über ihren
Wirt.

Es ist standardmäßig aus, was die Kisten des Originalspiels spielt. Im
Skirmish-Bildschirm **Game Options** öffnen und **Extra Upgrade Crates**
anhaken; `[Skirmish] ExtraUpgradeCrates=` in VERA.INI und jede gespeicherte
Aufstellung behalten es. Ein Netzwerk-Match eines Launchers (`tools/spawn`) kann
`[Settings] ExtraUpgradeCrates=yes` in seiner Spawn-Datei setzen. Die
Game-Options-Box von LAN- und Online-Räumen bietet das Häkchen noch nicht; LAN-Räume
tragen den Wert weiterhin in ihren Optionen. Kampagnenmissionen spielen ohne sie.
Ein Spielstand behält die Einstellung, mit der sein Match begann.

## So funktioniert es

`GameOptions::extra_upgrade_crates` hält die Option und
`CrateMultipliers::extra_levels` die Zähler einer Einheit; `ScenarioSession`
liest die Option nur dort, wo die Szene die Optionen ihres Raums spielt. Aus
bleiben Kistenwurf, Waffen, Reichweite, Feuerrate und Selbstheilung wie zuvor,
und der Desync-Hash nimmt die Option und die Zähler erst auf, sobald sie gesetzt
sind.
