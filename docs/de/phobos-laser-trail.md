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

Diese Seite beschreibt die umgesetzte Teilmenge und die dokumentierten
Restabweichungen; sie behauptet keine vollständige Phobos-Parität.

LaserTrail-Daten stehen in `artmd.ini` sowie – für AttachEffects und den
VoxelAnim-Fallback – in `rulesmd.ini`:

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
IsHideable=true                  ; Boolean; verborgen bei HideLaserTrailEffects=yes

[SOMEPROJECTILE]                 ; Projektil-ART-Bildabschnitt
LaserTrail.Types=SOMETRAIL       ; Typnamenliste

[SOMETECHNO]                     ; Techno-ART-Bildabschnitt
LaserTrailN.Type=SOMETRAIL       ; N = 0, 1, 2, ...
LaserTrailN.FLH=0,0,0            ; vorwärts, seitlich, Höhe
LaserTrailN.IsOnTurret=false     ; Boolean
```

```ini
[AttachEffectTypes]
0=SOMEEFFECT
[SOMEEFFECT]                     ; rulesmd.ini
LaserTrail.Type=SOMETRAIL         ; eine nicht-intrinsische Spur je Instanz

[SPARK]                          ; rulesmd.ini VoxelAnimType
LaserTrail.Types=SOMETRAIL       ; Fallback ohne ART-Liste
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
  oder Pixeloffsets. Pro Objekt werden höchstens 64 intrinsische
  `LaserTrailN`-Slots gelesen.
- **AttachEffect**: `AttachEffectTypeClass` liest `LaserTrail.Type` aus seinem
  `[AttachEffectTypes]`-Regelabschnitt als Namen aus `[LaserTrailTypes]`; leere
  und `none`-Namen sind null. Ein lebendes `AttachEffectClass` hängt beim
  Konstruieren eine nicht-intrinsische Spur an (FLH `0,0,0`,
  `IsOnTurret=false`) und entfernt beim Zerstören genau diese Spur. Mehrere
  AttachEffects, auch kumulative Duplikate desselben Typs, besitzen jeweils
  eine eigene Spur und Historie in Anhängereihenfolge; ein Refresh ohne neue
  Instanz erzeugt keine neue Spur. Die intrinsische 64-Slot-Grenze gilt für
  diese Liste nicht. Typwechsel bauen nur intrinsische Spuren neu auf und
  erhalten AttachEffect-Spuren; das Entfernen einer Instanz entfernt ihre Spur.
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
- **Tunnel**: Phobos' `FootExt::IsInTunnelState` stammt ausschließlich aus den
  nativen `FootClass::TunnelAI`-Hooks (`UnitClass` `0x735A26`/`0x736005`,
  `InfantryClass` `0x51B389`/`0x51BA94`) der Kartenröhren-Bewegung
  (`UnitClass::TubeMovement` `0x7359F0`, `CellClass::GetTubeAtCell` `0x484F20`).
  VERA bildet ihn auf denselben nativen TubeClass-Zustand
  `GameEntity::active_tube()` ab. VERAs `TunnelRuntime`-Locomotor ist der
  eigene `TunnelLocomotionClass` (CLSID `{4A582743-9839-11D1-B709-00A024DDAFD1}`,
  `0x7E9A50`, Konstruktor `0x728A00`, Vtable `0x7F5A24`); kein Retail-Typ
  wählt ihn, und er setzt Phobos' `IsInTunnelState` nicht, daher bleibt er
  bewusst ausgeschlossen. Beim Einfahren in den Tunnel werden die Spuren
  unsichtbar gesetzt und `LastLocation` geleert; beim Ausfahren wird sie erneut
  geleert, damit das erste Außen-Sample frisch beginnt und keine Linie über die
  Karte zieht.
- **Typwechsel**: Ein Techno-Typwechsel (`FootExt::UpdateTypeData`) baut die
  intrinsischen Spuren aus den `LaserTrailN`-Slots des neuen Typs neu auf
  (inklusive FLH und `IsOnTurret`) und behält bestehende nicht-intrinsische
  AttachEffect-Spuren dahinter. Hat der neue Typ keine intrinsischen Slots und
  bleiben keine AttachEffects, wird der Owner entfernt. Bei Projektil-Typwechsel
  wird die Spurenliste entsprechend neu aufgebaut.
- **Besitzerfarbe**: Ändert sich der Besitzer eines Technos (Capture, Mind
  Control, `ChangeOwner`), erhalten `IsHouseColor=yes`-Spuren die neue
  Haus-Laserfarbe, analog zu Phobos' `HouseClass::ChangeOwnership`-Hook;
  andere Spuren behalten ihre Typfarbe.
- **DrawTypes**: `laser` erzeugt ein `LaserDrawClass`-Segment mit Typfarbe
  (oder Haus-Laserfarbe bei `IsHouseColor=yes`, ohne Besitzer Typfarbe),
  `Thickness` (für defekte Daten auf `0..=64` begrenzt), `IsIntense` als
  `supported` und `FadeDuration` (Standard 64). `ebolt` erzeugt einen EBolt mit
  `Bolt.DisableN`/`Bolt.ColorN`, `Bolt.Arcs`, `Bolt.ZAdjust`,
  `IsAlternateColor` und Lebensdauer `1 << (clamp(FadeDuration, 1, 31) - 1)`
  (Standard 17); die Phase stammt aus einer Presentation-Sequenz, nicht aus
  dem Sim-Main-RNG. `radbeam` erzeugt einen Strahl mit `FadeDuration` 15,
  `Beam.Amplitude` 40.0 und `Beam.Color` bzw. der Regel-Strahlfarbe.
- **Projektil-Timing**: Phobos aktualisiert eine Bullet-Spur zu Beginn seiner
  AI, vor dem Flug, mit der Vor-Bewegungs-Position `location` und
  `location + Velocity`. VERA sendet vor dem Kugelflug (in der gebatchten
  Phase 4a und – ohne getrennte Turn-Streams – vor dem seriellen
  Live-Object-Turn jedes Projektils) ein schreibgeschütztes
  `ProjectileLaserTrailSample` (ID, Projektiltyp, Besitzer, Position vor der
  Bewegung, Geschwindigkeit); die Presentation verarbeitet diese Samples nach
  dem Frame. Das Sampling ändert keinen Simulationszustand, RNG, Reihenfolge,
  Spielstand oder Hash. Das erste Sample kann sein erstes Segment erzeugen,
  und ein später im selben Frame zerstörtes Projektil trägt noch sein letztes
  Segment bei.
- **DropPodOnly**: betrifft nur mobile Foot-Techos; mit `DropPodOnly=yes` bleibt
  die Spur nur beim Ares-DropPod-Locomotor erhalten. Gebäude sind keine
  Foot-Klasse und werden nicht gefiltert; Projektile und VoxelAnims ebenfalls
  nicht. Bei der Landung löscht `DropPodTypeClass.cpp:155-157` jede Spur mit
  Typ `DropPodOnly` physisch aus der Liste der verknüpften Einheit, egal ob
  intrinsisch oder per AttachEffect; VERA entfernt sie ebenso, behält alle
  übrigen intrinsischen und AttachEffect-Spuren und baut eine gelöschte
  AttachEffect-Spur nicht neu auf, solange dieselbe Effect-Instanz angehängt
  bleibt. Wenn VERA dieselbe Einheit für einen späteren Ares-DropPod start
  wiederverwendet, stellt sie beim Eintritt in den neuen Drop die intrinsischen
  `DropPodOnly`-Slots des Typs mit frischer Historie wieder her, sodass der
  neue Drop an seinem eigenen Ort beginnt (Phobos initialisiert diese Slots
  beim Anlegen einer frischen Einheit).
- **Historie und Laden**: Die Spurhistorie ist reiner Presentation-Zustand und
  wird nicht in Spielständen oder Hashes gespeichert. Phobos serialisiert
  `LaserTrailClass`-Zustand (Visible, Cloaked, FLH, IsOnTurret, CurrentColor,
  LastLocation, Intrinsic); VERA ruft stattdessen in
  `MatchEffectsPresentation::reset_for_load` `LaserTrails::clear_on_load` auf
  und baut den Zustand aus den geladenen Live-Simulationsobjekten neu auf. Das
  erste Sample nach dem Laden setzt nur den Startpunkt; so entsteht kein
  Segment zwischen Historie vor und Welt nach dem Laden.
- **IsHideable**: Der Client-Schalter ist `[Phobos] HideLaserTrailEffects` im
  importierten Profil (`VERA.INI`, importiert aus `RA2MD.INI`), beim Start mit
  exakter Abschnitts-/Schlüssel-Schreibweise gelesen und Standard `false`
  (`Phobos.INI.cpp:124`; das statische `true` bei `:71` wird überschrieben).
  Ist er an, kehrt `LaserTrailClass::Update` für Typen mit `IsHideable=yes`
  (Konstruktor-Standard `true`) vor jeder Änderung von `LastLocation` zurück;
  nicht verbergbare Typen laufen weiter. VERA bildet diesen frühen Return in
  Techno-, Projektil- und VoxelAnim-Updates nach, einschließlich des nativen
  Vorab-Füllens von Bullet/VoxelAnim-Samples und des Techno-`Uncloaking`-
  Resets, der `Update` umgeht. Mit Standard `false` verhalten sich alle Typen
  wie zuvor, bestehende Spielerdaten bleiben unberührt.

## Schalter und Grenzen

Bei `Phobos=auto` aktiviert ein `[LaserTrailTypes]`-Abschnitt oder ein
`LaserTrail*`-ART-Schlüssel den Phobos-Schalter; `Phobos=off` des Spielers
gewinnt weiterhin. Mit ausgeschaltetem Phobos oder ohne LaserTrail-Daten
(Retail) bleibt der Presentation-Owner leer. Gegen defekte Daten sind Techno-
Spuren auf 64 Slots und die Dicke auf `0..=64` begrenzt (üblich: 1–4 Slots,
Dicke 1–8).

## Restabweichungen

- Die EBolt-`phase` stammt aus einer Presentation-Sequenz statt aus Phobos'
  prozessweitem Main-RNG, damit die Presentation die Simulationszufälligkeit
  nie beeinflusst.
- Die Spurhistorie wird nicht serialisiert; beim Laden ruft
  `MatchEffectsPresentation::reset_for_load` `LaserTrails::clear_on_load` auf
  und baut die Presentation aus der Live-Simulation mit frischen Historien neu
  auf. Das ist eine bewusste Designabweichung: Spielstände und Sim-Hashes bleiben
  unabhängig von der Presentation, und das erste Sample nach dem Laden zieht
  keine Linie über die Ladegrenze. Phobos serialisiert dagegen
  `LaserTrailClass`-Felder.
- Die Schutzgrenzen für defekte Daten sind bewusste Robustheitsgrenzen: maximal
  64 Techno-Slots `LaserTrailN` und `Thickness` auf `0..=64` begrenzt (üblich
  sind 1–4 Slots und Dicke 1–8), siehe „Schalter und Grenzen“.
- `TunnelRuntime` und `DropPodOnly` haben keine offenen Semantik-Punkte mehr:
  Ersteres ist anhand der nativen Kartenröhren-Evidenz bewusst aus
  `IsInTunnelState` ausgeschlossen; Letzteres löscht die Spuren bei der Landung
  physisch und nutzt die oben dokumentierte Wiederverwendungs-Abbildung.