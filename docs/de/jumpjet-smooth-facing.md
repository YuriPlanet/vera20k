---
layout: default
title: "Glatte Jumpjet-Beschichtung"
lang: de
---

# Glatte Jumpjet-Beschichtung <a id="smooth-jumpjet-facing"></a>

[English](../jumpjet-smooth-facing.md) · [简体中文](../zh-CN/jumpjet-smooth-facing.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine VERA-Option, standardmäßig deaktiviert. Wenn es ausgeschaltet ist, drehen Jumpjet-Einheiten wie der Nighthawk wie im Originalspiel.

```ini
[JumpjetControls]
SmoothFacing=yes   ; default no
```

Das `rulesmd.ini` eines Mods oder eine Karte kann es festlegen. In einem Online-Spiel benötigt jeder Spieler die gleichen Regeln, die der Regelkompatibilitätscheck vergleicht.

## Was das Original macht <a id="what-the-original-does"></a>

Ein Jumpjet behält zwei Richtungen: die seines Körpers und die seines Bewegungsapparats. Während er sich bewegt, wird die Richtung des Bewegungsapparats in jedem Frame in einem Schritt auf den Körper kopiert (`JumpjetLocomotionClass::Update_Coordinates_And_Altitude`, `0x0054D67B..0x0054D692`). Das ergibt drei plötzliche Wendungen:

- **Erster Start:** Die Richtung des Bewegungsapparats beginnt bei der Herstellung der Einheit mit Osten (`Link_To_Object`, `0x0054AE19`), sodass der Körper nach Osten springt, bevor er sich auf seinen Kurs dreht.
- **Entladen:** Die Entladen-Mission dreht den Körper in einem Schritt in seine Austrittsrichtung (`Do_Turn`, `0x0054B6E0`), wobei die Richtung des Bewegungsapparats unverändert bleibt.
- **Nächster Start:** Der alte Kurs des Bewegungsapparats wird zurück auf den Körper kopiert (`Process` führt Update bei `0x0054AEF0` aus, bevor Zustand 0 bei `0x0054B046` dem Bewegungsapparat den Kurs des Körpers gibt).

## Was sich durch die Option ändert <a id="what-the-option-changes"></a>

- Am Boden wird die Richtung des Bewegungsapparates nicht auf den Körper übertragen. Der Start beginnt dann bei dem Kurs, den der Körper hat, und der Körper dreht sich auf seinen Kurs bei `JumpjetTurnRate=`.
- Beim Entladen dreht sich der Körper eines Jumpjets an seinem `ROT=` in die Austrittsrichtung und nicht in einem Schritt. Die Passagiere gehen wie zuvor, indem sie sich an die Kopfzeile orientieren, die der Körper trägt, wenn jeder aussteigt.

Nicht geändert: Wenden im Flug und die Wendungen anderer Befehle, die einem Jumpjet am Boden gegenüberstehen (ein einfacher Einsatz, Teamskript-Aktion 42).

Code: `update_coordinates_and_altitude` in `src/sim/movement/jumpjet_flight.rs` und `unit_mission_unload` in `src/sim/transport_unload.rs`.
