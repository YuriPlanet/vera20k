---
layout: default
title: "Optionaler Phobos-Turm- und Rohr-Rückstoß"
lang: de
---

# Optionaler Phobos-Turm- und Rohr-Rückstoß

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Das Original Yuri's Revenge besitzt bereits die Rückstoßkonfiguration und den Zustand, die Phobos dokumentiert; VERA20K liest diese Schlüssel in jedem Build. Ein Phobos-Spiel liest einen zusätzlichen Waffenschlüssel, `TurretRecoil.Suppress=`, und ersetzt den nativen Arm einer Bodenunit durch `UnitExt::RecordRecoilData`; VERA20K liest den Schlüssel und modelliert diesen Unit-Arm.

```ini
[VEHICLETYPE]                  ; ein beliebiger TechnoType-Abschnitt
TurretRecoil=                  ; boolesch, Standard false
TurretTravel=                  ; ganzzahlige Pixel, Standard 2
TurretCompressFrames=          ; Spielframes, Standard 1
TurretHoldFrames=              ; Spielframes, Standard 1
TurretRecoverFrames=           ; Spielframes, Standard 1
BarrelTravel=                  ; ganzzahlige Pixel, Standard: der Turmwert
BarrelCompressFrames=          ; Spielframes, Standard: der Turmwert
BarrelHoldFrames=              ; Spielframes, Standard: der Turmwert
BarrelRecoverFrames=           ; Spielframes, Standard: der Turmwert

[WEAPON]                       ; nur Phobos
TurretRecoil.Suppress=         ; boolesch, Standard false
```

Der Leser kopiert die ganze Turmkonfiguration in die Rohrkonfiguration und liest dann die vier Rohrschlüssel mit diesen Kopien als Standard; eine spätere Rules-Ebene, die den Abschnitt hat, aber einen Rohrschlüssel auslässt, setzt dieses Teil daher auf den aktuellen Turmwert zurück. Ein fehlender Abschnitt erreicht den Leser gar nicht. Frame-Anzahlen werden auf mindestens 1 begrenzt, der Weg behält sein Vorzeichen. Die vier `Barrel*`-Schlüssel erben, solange sie nicht geschrieben sind, und der Waffenschalter gilt nur, während Phobos spielt.

## Native Stelle

`TechnoTypeClass::Constructor` (`0x711412..0x711454`) beginnt mit `TurretRecoil=false` und `[Weg=2, Kompression=1, Erholung=1, Halten=1]` für beide Teile; der erhaltene Leser `0x715269..0x7153DA` liest die Schlüssel oben in dieser Reihenfolge. Der Konstruktor von `TechnoClass` (`0x6F2F61..0x6F2FA9`) und `InitManagers` (`0x6F4277..0x6F42E3`) kopieren die vier Ganzzahlen in jedes Laufzeitteil und starten mit Nullverschiebung.

Der erfolgreiche `FireAt`-Abschluss (`0x6FF0B7..0x6FF15B`) verlangt virtuelles `HasTurret` und das `TurretRecoil` des Typs und spannt dann Turm und Rohr getrennt (der eigenständige Rumpf `0x70ECE0` tut dasselbe; `Mission_Missile` ruft ihn auf). Ein Teil mit Weg 0 bleibt unverändert. Sonst geht das Teil in die Kompression mit Countdown `max(compress, 1)` und Geschwindigkeit `travel / countdown`; eine vorhandene Verschiebung wird **nicht** genullt, sodass ein Nachfeuern während Kompression, Halten oder Erholung dort weiterläuft. `Techno AI` (`0x6FA4D1..0x6FA4FB`) schiebt Turm und dann Rohr mit `0x70ED10` voran: Jeder aktive Besuch addiert Geschwindigkeit und dekrementiert den Countdown vor der Grenze; Kompression geht in Halten über (Geschwindigkeit null), ein Ein-Frame-Halten geht direkt weiter, Halten geht in Erholung über mit Geschwindigkeit `-travel / max(recover, 1)`, und Erholung löscht den Zustand und setzt den Weg exakt auf null. Das sind Besuchs-Countdowns, keine Scenario-Uhr-Timer.

Die Retail-Typen `GTGCAN` und `CAEAST02` lesen beide `TurretRecoil=yes`, Turmweg 0 und Rohr `[8, 3, 3, 40]`: `0x6FA4D1` beendet die Kompression beim Besuch 3, das Halten bei 6 und die Erholung bei 46. Das originale `FPCW=0x0E7F` schneidet jeden gespeicherten Float ab, sodass Stock-`8/3` die Geschwindigkeit `0x402AAAAA` und einen Peak von `0x40FFFFFF` knapp unter 8 ergibt.

Der Phobos-Hook `TechnoClass_FireAt_TurretRecoil` (`0x6FF0DD`,
`src/Ext/Techno/Hooks.Firing.cpp:820-833`) kehrt bei jedem Schuss zu `0x6FF15B`
zurück, sodass der native Arm in einem Phobos-Spiel nie läuft. Ohne Unterdrückung
ruft er für eine `UnitClass` `UnitExt::RecordRecoilData`
(`src/Ext/Unit/Body.cpp:423-460`) auf: das nullt beide `TravelSoFar` und spannt
sie dann. Nur eine `UnitClass` zeichnet auf; ein Gebäude oder eine Infanterie
erreicht keinen Arm. VERA20K reproduziert das Null-und-Arm für
`EntityCategory::Unit`. Nicht-Units behalten den nativen Arm, weil die
Erweiterung nur `VehicleType` dokumentiert und der Non-Unit-Skip den
Stock-Gebäuderückstoß entfernen würde; das ist eine bewusste Abweichung von
Phobos. Der direkte Arm der EMP-Kanone (`building_missile.rs`,
`0x0044D48C..0x0044D4BB`) ist kein FireAt-Abschluss des Hooks; VERA20K wendet
`TurretRecoil.Suppress` auch dort an, was der dokumentierten Bedeutung pro Waffe
entspricht.

## Wo VERA20K es besitzt

- `rules/recoil.rs` — `RecoilConfig`, der erhaltene Leser mit der Turm-zu-Rohr-Kopie, seine Begrenzungen und die Vier-Parameter-Reihenfolge.
- `rules/weapon_type.rs` — `phobos_turret_recoil_suppress`, mit dem Phobos-Leser gelesen, damit der Waffenschlüssel den Schalter öffnet; `turret_recoil_suppressed` fragt außerdem, ob Phobos spielt.
- `sim/entity_store/voxel_recoil.rs` und `sim/game_entity/voxel_recoil_state.rs` — die zwei Teile, natives `fire`, Phobos'
  Null-dann-Spannen, die Besuchsübergänge und die unveränderlichen Zeichenausgaben.
- `sim/world/world_spawn/construction.rs` — die `InitManagers`-Kopie beim Erzeugen.
- `sim/combat/world_fire.rs` — der Arm nach einem erfolgreichen Abschuss, das
  Null-dann-Spannen der Unit und das Tor für unterdrückte Waffen.
- `sim/world/techno_ai/building_missile.rs` — der direkte Arm der EMP-Kanone mit
  demselben Unterdrückungstor.
- `sim/world/techno_ai/common_body.rs` — der Lauf von `Techno AI` vor `ChargeTurret`.
- `app/presentation/instances/shp.rs` und `model_art.rs` — die Turm- und Rohrverschiebungen und die Voxel-Cache-Umgehung, solange ein Teil in Bewegung ist.

Rückstoß ändert nur das Zeichnen: kein RNG-Zug, kein Uhr-Timer, kein Detach, und er bleibt aus dem Simulationshash ausgeschlossen, wie der benachbarte Turm-Animationsframe. Er wird für visuelle Kontinuität gespeichert.

## Kompatibilitätshinweise

- Rust speichert Geschwindigkeit und Weg als `f32` (Runden zur nächsten Zahl), wo das Original über x87 abschnitt; über sechzig Stock-Besuche stimmen beide in jedem Zustand und Countdown überein und unterscheiden sich in den festgehaltenen Historien um höchstens 0,00002 Modelleinheiten. Beide enden exakt bei null.
- Die Phobos-Seite nennt ihre eigene Umsetzung eine Simulation statt ein Reverse-Engineering-Ergebnis; VERA20K folgt den oben genannten Originalinstruktionen.
- Der Phobos-Hook überspringt den nativen FireAt-Arm auch für Nicht-Units. VERA20K behält dort den nativen Arm, weil die Erweiterung nur `VehicleType` dokumentiert und der Stock-Gebäuderückstoß nicht mit dem Schalter verschwinden darf; das ist eine bewusste Abweichung von Phobos, nicht von gamemd.
- Der direkte Arm der EMP-Kanone liegt außerhalb des FireAt-Hooks, daher unterdrückt Phobos ihn nicht. VERA20K wendet den Waffenschlüssel auch dort an und folgt damit der dokumentierten Bedeutung pro Waffe statt der Reichweite des Hooks.
- `TurretRecoil.Suppress` ist reine Darstellung und ändert weder Schuss, Schaden, Nachladen, RNG noch den Simulationshash.
