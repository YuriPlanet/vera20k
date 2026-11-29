---
layout: default
title: "Optionale visuelle Darstellung der Ares-Waffen"
lang: de
---

# Optionale visuelle Darstellung der Ares-Waffen <a id="optional-ares-weapon-visuals"></a>

[English](../ares-weapon-visuals.md) · [简体中文](../zh-CN/ares-weapon-visuals.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Build eine Waffe ihren Strahlungsstrahl, ihren elektrischen Bolzen und ihre Schall-/Magnetron-/Laserwelle einfärben, eine Welle gegen ausgewählte Zielklassen umkehren, eine Tiberian Sun-Laserwelle abfeuern und eine abgetrennte Railgun abfeuern.

```ini
[MyRadBeam]                      ; rulesmd.ini WeaponType section
IsRadBeam=yes
Beam.Color=255,0,128             ; else ChronoBeamColor (temporal) or RadColor
Beam.Duration=15                 ; frames
Beam.Amplitude=40.0
Beam.IsHouseColor=no             ; yes keeps the firing House's colour

[MyBolt]
IsElectricBolt=yes
Bolt.Color1=255,255,255          ; first outer, second outer, centre strand
Bolt.Color2=0,0,255
Bolt.Color3=128,128,255
Bolt.ParticleSystem=SparkSys     ; `none` spawns none; unset: DefaultSparkSystem

[MySonic]
IsSonic=yes
Wave.Color=0,0,64                ; three ints, added per channel
Wave.Intensity=0,256,256         ; three ints, per-channel brightening
Wave.IsHouseColor=no             ; yes: the owner's House colour as Wave.Color
Wave.ReverseAgainstVehicles=no   ; default IsMagBeam
Wave.ReverseAgainstAircraft=no
Wave.ReverseAgainstBuildings=no
Wave.ReverseAgainstInfantry=no
Wave.ReverseAgainstOthers=no

[MyLaserWave]                    ; past IsLaser/IsElectricBolt/IsRadBeam/IsRadEruption
Wave.IsLaser=yes                 ; WaveClass type 1; ignored with IsMagBeam
Wave.IsBigLaser=no               ; yes: type 2, the narrower BigLaser corners
AmbientDamage=10                 ; struck on the beam's cells each of its 22 frames

[MyRail]
IsDetachedRailgun=yes            ; railgun line and system on every shot
```

Andere Spiele ignorieren alle oben genannten Tasten und behalten die Stock-Drawing- und Wave-Regeln bei.

## Wellenregeln in Ares-Spielen <a id="wave-rules-in-ares-games"></a>

Jede Schall- und Magnetronwelle wird durch Ares‘ `CreateWave` erzeugt, daher gelten diese auch für Einzelhandelswaffen (und für die Laserwellen, die nur Ares erzeugt):

- Der Konstruktor erhält zuerst die Startquelle und dann das Ziel.
- Eine Welle folgt weiter, während ihr Ziel in Reichweite bleibt: Ein Magnetron fragt den InRange des Besitzers nach dem Schlitz, der es abgefeuert hat, andere Wellen vergleichen den `Range` der Waffe mit der 3D-Entfernung zwischen Besitzer und Ziel über die Quadratwurzel von zwei (die Standardregel war ein fester Wert von 2172 Leptonen). Der Strahl wird vom FLH dieses Schlitzes gezogen.
- Eine Waffe mit `AmbientDamage` beschädigt die Zellen, die das vorherige Update aufgezeichnet hat, bevor die Welle aktualisiert wird, und zwar für jeden Wellentyp; Der Schaden wird durch die abgefeuerte Waffe verursacht, nicht durch die aktuelle Primärwaffe des Besitzers. Eine Waffe ohne sie verursacht keine Wirkung.
- Bei jedem Schuss wird eine Laserwelle (`TechnoClass_Fire_OtherWaves 10056E60`, Haken `0x6FF5F5`) erzeugt, die die Wellenverbindung des Schützen ersetzt. Sein Konstruktor schiebt beide Endpunkte um 5 % übereinander und zeichnet die Zellen unter dem Balken einmal auf; es wird nie wieder aktualisiert. Mit jedem Frame werden diese Zellen beschädigt, dann sinkt die Intensität von 160 auf 6 und bleibt unter 32 (22 Frames). Es wird als Sonic-Polygon gezeichnet, das je nach Intensität rot und blau wird, oder je nach `Wave.Color`/`Wave.Intensity` der Waffe (Standard 64,0,96 und 0,0,0, die Standardmischung), immer wie auf Detailstufe 2.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_weapon.rs`: die Schlüssel (WeaponTypeExt-Konstruktor `100548B0`, `LoadFromINIFile 10055520`); `Bolt.ParticleSystem` wird vom bestellten Prozessor in `rules/native_processing.rs` gefunden.
- `sim/combat/radiation_beam.rs`: Ares-Hooks von SpawnRadBeam (`10056010`/`10056080`, gamemd `0x6FD64A`/`0x6FD79C`); Präsentation löst die Hausfarbe auf (+0x56F9).
- `sim/combat/electric_bolt.rs`, `render/electric_bolt.rs`: CreateBolt und die Schraubenfarbe und Partikelhaken (`10056350`, `100561F0`..`100562C0`).
- `sim/combat/world_fire.rs`: abgetrennte Railguns (`1004D0C0`/`1004D0F0`).
- `sim/world/mod.rs`, `sim/world/techno_ai.rs`, `sim/wave.rs`: CreateWave (`10055160`), WaveClass_Update (`100571A0`), Update_Beam (`10057290`) und DamageCell (`10056FA0`); Der Wave-Slot des Eigentümers ist TechnoExt+8 auf der Entität.
- `sim/combat/world_fire.rs`: der Laserarm von TechnoClass_Fire_OtherWaves (`10056E60`); `sim/wave.rs` enthält den Konstruktor der Lasertypen und die Draw_NonMagnetic-Geometrie (`0x75E950`, `0x761640`).
- `app/presentation/fire_effects.rs`, `render/wave_geometry.rs`, `render/terrain_surface_lines.wgsl`: GetWaveColorData (`10055270`) und ModifyWaveColor (`10055920`) als Flächenlinienmodus 11 und die Tischklemme 89999 (`100570B0`). Laser: Draw_Laser (`0x7609E0`) als `WavePolygon::Laser`, mit WaveClass_Draw_Colors/Draw2/Draw3 (`10057080`/`10057000`/`10057040`) und Draw_NodLaser_Details (`10057120`).

## Nicht portiert <a id="not-ported"></a>

Nichts in dieser Kette. Die Ares-Laserwelle zieht durch das gemeinsame zusammenhängende Z-Raster; Der ringumwickelte Z-Zweig von Draw_Laser (Einschub 2) wird wie bei Sonic und MagBeam nur für Tests aufbewahrt.
