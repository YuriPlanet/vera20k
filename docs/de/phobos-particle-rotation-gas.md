---
layout: default
title: "Zielausrichtung von Feuerpartikeln und Gasdrift"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Zielausrichtung von Feuerpartikeln und Gasdrift

Zwei Phobos-Partikelschlüssel: Der eine entscheidet, ob ein Feuer-Partikelsystem
dem sich drehenden Besitzer folgt; der andere begrenzt die Drift eines
Gaspartikels.

```ini
[ParticleSystemType]
AdjustTargetCoordsOnRotation=yes  ; Boolean, Standard yes

[ParticleType]
Gas.MaxDriftSpeed=2               ; Ganzzahl, Standard 2 (in TS 5)
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[ParticleSystemType] AdjustTargetCoordsOnRotation` | `yes` | `no` lässt ein Feuer-System beim Drehen des Besitzers Ort und Ziel behalten |
| `[ParticleType] Gas.MaxDriftSpeed` | `2` | Absolutes Limit für jedes horizontale Gas-Driftwort |

`Gas.MaxDriftSpeed=` gehört zum **Partikeltyp** (`[ParticleType]`), den
`HoldsWhat=` des Systems nennt, nicht zum Partikelsystem. Phobos liest den
Schlüssel aus `ParticleTypeExt`; in einem `[ParticleSystemType]`-Abschnitt hat
er keine Wirkung.

## Die nativen Pfade

`ParticleSystemClass::AI_Fire @ 0x0062F9A0` prüft die Körperdrehung des
Besitzers und erreicht `0x0062FA41` nur während der Drehung. Dieser Block
berechnet den Zielpunkt entlang der Blickrichtung, schreibt ihn nach System
`+0xD4` und ruft `SetLocation` mit dem FLH des Besitzers auf. Er setzt außerdem
das Byte „Ziel geschwungen“, das die Spawn-Kadenz alle drei Frames erlaubt. Der
Phobos-Hook `ParticleSystemClass_FireAI_TargetCoords` bei `0x0062FA41` springt
bei `no` nach `0x0062FBAF` und überspringt all das: Ort, Ziel und normale
`SpawnFrames=`-Kadenz bleiben unverändert.

`ParticleClass::Gas_AI @ 0x0062BD50` würfelt nur bei `Random() % 8 == 0` eine
Drift, addiert `-1..=1` auf eine Achse und begrenzt danach beide Achsen. Die
nativen Grenzen sind die Literale `-2` bei `0x0062BE0C` und `2` bei
`0x0062BE2B`. Der Phobos-Hook `ParticleClass_Gas_AI_DriftSpeed` bei
`0x0062BE30` ersetzt sie durch `-Gas.MaxDriftSpeed` und `Gas.MaxDriftSpeed`.
Er prüft zuerst `> max` und dann `< -max`; der native Code prüft zuerst die
untere Grenze, was sich nur bei einem negativen Wert unterscheidet.

## Zuständigkeit in VERA20K

- `rules/particle_system_type.rs`: `adjust_target_coords_on_rotation`.
- `rules/particle_type.rs`: `gas_max_drift_speed`.
- `rules/ruleset/lookup.rs`: die Phobos-geschalteten Auflöser
  (`particle_system_adjust_target_coords_on_rotation`,
  `particle_gas_max_drift_speed`); bei ausgeschaltetem Phobos antworten sie mit
  `yes`/`2`.
- `sim/particles/fire.rs`: `tick_system_with` führt den Schwungblock nur bei
  `yes` aus.
- `sim/particles/gas.rs`: `roll_drift` begrenzt mit dem aufgelösten Limit und
  den nativen geordneten Vergleichen, nicht mit `i32::clamp`.
- `rules/ruleset/config_hash.rs`: der Teil `phobos-particle-settings-v1`, nur
  bei einem vom Standard abweichenden Schlüssel aufgenommen.

## Kompatibilitätshinweise

- Ein negativer `Gas.MaxDriftSpeed=` behält Phobos' geordnete Prüfungen
  (`> max` zuerst, dann `< -max`), sodass sich der Bereich umkehrt. VERA bildet
  das nach, statt den Wert abzulehnen.