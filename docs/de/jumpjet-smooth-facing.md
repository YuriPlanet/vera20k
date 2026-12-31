---
layout: default
title: "Weiche Jumpjet-Ausrichtung"
lang: de
---

# Glatte Jumpjet-Beschichtung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Eine VERA-Option, standardmäßig deaktiviert. Wenn es ausgeschaltet ist, drehen Jumpjet-Einheiten wie der Nighthawk wie im Originalspiel.

```ini
[JumpjetControls]
SmoothFacing=yes   ; default no
```

Das `rulesmd.ini` eines Mods oder eine Karte kann es festlegen. In einem Online-Spiel benötigt jeder Spieler die gleichen Regeln, die der Regelkompatibilitätscheck vergleicht.

## Was das Original macht

Ein Jumpjet behält zwei Richtungen: die seines Rumpfs und die seines Locomotors. Während er sich bewegt, wird die Richtung des Locomotors in jedem Frame in einem Schritt auf den Rumpf kopiert (`JumpjetLocomotionClass::Update_Coordinates_And_Altitude`, `0x0054D67B..0x0054D692`). Das ergibt drei plötzliche Wendungen:

- **Erster Start:** Die Richtung des Locomotors beginnt bei der Herstellung der Einheit mit Osten (`Link_To_Object`, `0x0054AE19`), sodass der Rumpf nach Osten springt, bevor er sich auf seinen Kurs dreht.
- **Entladen:** Die Entladen-Mission dreht den Rumpf in einem Schritt in seine Austrittsrichtung (`Do_Turn`, `0x0054B6E0`), wobei die Richtung des Locomotors unverändert bleibt.
- **Nächster Start:** Der alte Kurs des Locomotors wird zurück auf den Rumpf kopiert (`Process` führt Update bei `0x0054AEF0` aus, bevor Zustand 0 bei `0x0054B046` dem Locomotor den Kurs des Rumpfs gibt).

## Was sich durch die Option ändert

- Am Boden wird die Richtung des Locomotores nicht auf den Rumpf übertragen. Der Start beginnt dann bei dem Kurs, den der Rumpf hat, und der Rumpf dreht sich auf seinen Kurs bei `JumpjetTurnRate=`.
- Beim Entladen dreht sich der Rumpf eines Jumpjets an seinem `ROT=` in die Austrittsrichtung und nicht in einem Schritt. Die Passagiere gehen wie zuvor, indem sie sich an die Kopfzeile orientieren, die der Rumpf trägt, wenn jeder aussteigt.

Mit eingeschaltetem Phobos ist die Entladedrehung auch ohne diese Option allmählich, und die Richtung des Lokomotors dreht sich mit dem Rumpf (Vtable-Eintrag `0x7ECDB4`), sodass der nächste Start sie beibehält.

Nicht geändert: Wenden im Flug und die Wendungen anderer Befehle, die einem Jumpjet am Boden gegenüberstehen (ein einfacher Einsatz, Teamskript-Aktion 42).

Code: `update_coordinates_and_altitude` in `src/sim/movement/jumpjet_flight.rs` und `unit_mission_unload` in `src/sim/transport_unload.rs`.
