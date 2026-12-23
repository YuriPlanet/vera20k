---
layout: default
title: "Laser-Spuren (LaserTrail)"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Laser-Spuren (LaserTrail)

Phobos LaserTrails geben Technos, Projektilen und VoxelAnims eine oder mehrere
farbige Spuren, gezeichnet als Laser, EBolt oder RadBeam. Das Feature ist in
jedem Build enthalten, wird über den Phobos-Schalter aktiviert und bleibt bei
Retail-Daten ohne LaserTrail-Schlüssel aus.

Alle LaserTrail-Daten stehen in `artmd.ini`:

```ini
[LaserTrailTypes]
0=SOMETRAIL

[SOMETRAIL]                      ; LaserTrailType-Abschnitt (Name = Typname)
DrawType=laser                   ; laser | ebolt | radbeam, Standard laser
FadeDuration=                    ; Ganzzahl; Standard 64 / 17 / 15 je DrawType
SegmentLength=128                ; Ganzzahl, Mindestlänge eines Segments
IgnoreVertical=false             ; Boolean
CloakVisible=false               ; Boolean
CloakVisible.DetectedOnly=false  ; Boolean
IsHouseColor=false               ; Boolean
Color=255,0,0                    ; R,G,B
Thickness=4                      ; Ganzzahl
IsIntense=false                  ; Boolean
IsAlternateColor=false           ; Boolean
Bolt.Color1=                     ; R,G,B
Bolt.Disable1=false              ; Boolean
Bolt.Color2=                     ; R,G,B
Bolt.Disable2=false              ; Boolean
Bolt.Color3=                     ; R,G,B
Bolt.Disable3=false              ; Boolean
Bolt.Arcs=8                      ; Ganzzahl
Bolt.ZAdjust=0                   ; Ganzzahl
Beam.Color=                      ; R,G,B; Standard [Radiation] Color
Beam.Amplitude=40.0              ; Fließkommazahl
DropPodOnly=false                ; Boolean
IsHideable=true                  ; Boolean, in VERA ohne Wirkung

[SOMEPROJECTILE]                 ; Projektil-ART-Bildabschnitt
LaserTrail.Types=SOMETRAIL       ; Typnamenliste

[SOMETECHNO]                     ; Techno-ART-Bildabschnitt
LaserTrailN.Type=SOMETRAIL       ; N = 0, 1, 2, ...
LaserTrailN.FLH=0,0,0            ; vorwärts, seitlich, Höhe
LaserTrailN.IsOnTurret=false     ; Boolean
```

## Registrierung und Typen

`[LaserTrailTypes]` ist die Registrierung; die Schlüsselnamen sind beliebig,
jeder Wert ist ein LaserTrailType-Name. Die Reihenfolge des ersten Auftretens
bleibt erhalten, Namen werden ohne Beachtung der Groß-/Kleinschreibung
dedupliziert. Fehlt der gleichnamige Abschnitt, gelten die Konstruktorwerte
oben. Jeder verwendete Typ muss registriert sein; unbekannte Namen in Listen
werden ignoriert.

`[SOMETRAIL]` ist der Abschnitt des Typs (Name = Typname, wie Phobos
`Enumerable`). Schlüssel sind case-sensitiv; `DrawType` ist case-insensitiv,
ungültige Werte behalten den aktuellen Wert (`laser`). Zahlen, Booleans, Farben
und nullable Werte laufen über die gemeinsamen Phobos/INI-Reader
(`read_phobos_*`). `FadeDuration` ist nullable und fällt je DrawType auf 64
(laser), 17 (ebolt) oder 15 (radbeam) zurück; `Beam.Color` und `Bolt.Color1..3`
sind nullable Farben. Die Lesereihenfolge entspricht
`LaserTrailTypeClass::LoadFromINI`; Standardwerte stammen aus dem
Phobos-Konstruktor, nicht aus Retail-INI-Werten.

## Zuordnung

- **TechnoType**: `LaserTrailN.Type/FLH/IsOnTurret` werden ab `N=0` aus dem
  ART-Bildabschnitt gelesen; der Scan endet beim ersten fehlenden oder nicht
  registrierten `.Type`. `FLH` ist standardmäßig `0,0,0`, `IsOnTurret` `false`.
  Jeder Slot behält Typ, Offset und Turret-Flag getrennt, sodass mehrere Spuren
  mit eigener Farbe, Dicke und Deckkraft von Rumpf und Turret starten können.
  Der Offset folgt `TechnoExt::GetFLHAbsoluteCoords`
  (`sim::combat::fire_coord::laser_trail_coordinate`) ohne Waffen-, Besatzungs-
  oder Pixeloffsets.
- **Projektil**: `LaserTrail.Types` aus dem ART-Bildabschnitt; bei gesetztem
  `Image=` wird dessen Abschnitt bevorzugt, sonst die Typ-ID. Bei einem
  Typwechsel werden die Spuren neu aufgebaut, bei `Inviso` geleert.
- **VoxelAnim**: VERA liest `LaserTrail.Types` bevorzugt aus dem ART-Bild-
  abschnitt, damit alle LaserTrail-Angaben in `artmd.ini` bleiben können. Ist
  die Liste dort leer oder fehlt sie, gilt als Kompatibilitäts-Fallback das
  native Phobos-Schlüsselwerk `[VoxelAnimType] LaserTrail.Types` in
  `rulesmd.ini`. Eine nichtleere ART-Liste überschreibt den Fallback.

## Laufzeitverhalten

Der Zustand liegt im Presentation-Owner (`app::presentation::laser_trails`),
liest jeden Logik-Frame die Live-Sim und schreibt nie in `Simulation`,
Speicherstände, Hashes oder RNG.

- Zuerst wird nur die aktuelle Position gemerkt; ein Segment entsteht nur, wenn
  der quadrierte Abstand **strikt größer** als `SegmentLength²` ist. Danach wird
  die letzte Position immer ersetzt, auch ohne Zeichnung.
- Gezeichnet wird nur bei sichtbarem, nicht getarntem Objekt und bei
  `IgnoreVertical=yes` nur, wenn `|dx| > 16` oder `|dy| > 16`; reine
  Vertikalbewegung aktualisiert die Historie trotzdem.
- **Tarnung**: `CloakVisible=no` verbirgt die Spur bei getarntem Techno.
  `CloakVisible=yes` mit `CloakVisible.DetectedOnly=yes` verbirgt sie nur vor
  nicht verbündeten, nicht beobachtenden Betrachtern ohne Sensor in der Zelle
  des Besitzers; Verbündete und Beobachter sehen sie. Beim `Uncloaking` mit
  `CloakVisible=no` wird die Historie auf die aktuelle Position zurückgesetzt,
  ohne Segment. Transport/Limbo leert die Historie.
- **DrawTypes**: `laser` erzeugt ein `LaserDrawClass`-Segment mit Typfarbe
  (oder Haus-Laserfarbe bei `IsHouseColor=yes`, ohne Besitzer Typfarbe),
  `Thickness` (für defekte Daten auf `0..=64` begrenzt), `IsIntense` als
  `supported` und `FadeDuration` (Standard 64). `ebolt` erzeugt einen EBolt mit
  `Bolt.DisableN`/`Bolt.ColorN`, `Bolt.Arcs`, `Bolt.ZAdjust`,
  `IsAlternateColor` und Lebensdauer `1 << (clamp(FadeDuration, 1, 31) - 1)`
  (Standard 17); die Phase stammt aus einer Presentation-Sequenz, nicht aus
  dem Sim-Main-RNG. `radbeam` erzeugt einen Strahl mit `FadeDuration` 15,
  `Beam.Amplitude` 40.0 und `Beam.Color` bzw. der Regel-Strahlfarbe.
- **DropPodOnly**: betrifft nur mobile Foot-Techos; mit `DropPodOnly=yes` bleibt
  die Spur nur beim Ares-DropPod-Locomotor erhalten. Gebäude sind keine
  Foot-Klasse und werden nicht gefiltert; Projektile und VoxelAnims ebenfalls
  nicht.
- **IsHideable**: Phobos wertet es nur mit dem globalen Client-Schalter
  `HideLaserTrailEffects` aus. VERA hat keinen solchen Schalter; der Schlüssel
  wird gelesen, hat aber keine Laufzeitwirkung.

## Schalter und Grenzen

Bei `Phobos=auto` aktiviert ein `[LaserTrailTypes]`-Abschnitt oder ein
`LaserTrail*`-ART-Schlüssel den Phobos-Schalter; `Phobos=off` des Spielers
gewinnt weiterhin. Mit ausgeschaltetem Phobos oder ohne LaserTrail-Daten
(Retail) bleibt der Presentation-Owner leer. Gegen defekte Daten sind Techno-
Spuren auf 64 Slots und die Dicke auf 64 begrenzt (üblich: 1–4 Slots, Dicke
1–8). Die Effekte nutzen die bestehenden Owner `Lasers`, `ElectricBolts` und
`RadiationBeams`; die automatisierten Tests decken Daten, Geometrie und
Owner-Zuordnung ohne GPU-Capture ab.