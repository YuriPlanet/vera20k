---
layout: default
title: "Überrollneigung und -verlangsamung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Überrollneigung und -verlangsamung

Diese Phobos-Funktion steckt in jedem Build und schaltet sich mit dem
Phobos-Schalter ein. Sie steuert, wie ein Drive-Fahrzeug kippt, während es ein
anderes Fahrzeug oder eine Mauer überrollt, und wie weit ein Fahrzeug mit
`MovementZone=CrusherAll` dabei abbremst. Phobos hakt auch die Ship-Basisrate
an; VERAs Ship-Zweig ist noch nicht angeschlossen und steht unter
Restabweichungen.

```ini
[General]
CrushSlowdownMultiplier=0.2       ; Double, Standard 0.2
SkipCrushSlowdown=false           ; Boolean, Standard false

[VEHICLETYPE]
TiltsWhenCrushes.Vehicles=        ; Boolean, Standard aus TiltsWhenCrushes=
TiltsWhenCrushes.Overlays=        ; Boolean, Standard aus TiltsWhenCrushes=
CrushForwardTiltPerFrame=         ; Float, Standard -0.050000001
                                  ; Ship beim Überrollen von Overlays: -0.02
CrushOverlayExtraForwardTilt=0.02 ; Float, Standard 0.02
CrushSlowdownMultiplier=          ; Standard aus [General]
SkipCrushSlowdown=                ; Standard aus [General]
```

`TiltsWhenCrushes.Vehicles` ersetzt das originale `TiltsWhenCrushes=`-Byte
beim Schreibvorgang `0x4B1A4B` und steuert den Per-Cell-Schluss bei `0x741941`.
Ein false-Wert überspringt beides; ein true-Wert schreibt die vorgegebene Rate
auch bei einer aktuellen Rate ungleich null, wie der Phobos-Haken.
`TiltsWhenCrushes.Overlays` macht dasselbe für die Basis-Schreibvorgänge
`0x4B19F7` / `0x6A108D` und steuert die Extra-Addition bei `0x73B05B`. Fehlt
der Typenschlüssel, gilt das originale Verhalten; bei ausgeschaltetem
Phobos-Schalter werden die Schlüssel nicht gelesen.

`CrushForwardTiltPerFrame` ist die Vorwärts-Kipprate, die beim Beginn des
Überrollens geschrieben wird. Sie ersetzt die originalen `-0.05` für
Drive-Fahrzeuge. Phobos gibt einem Ship beim Überrollen eines Overlays einen
separaten `-0.02`-Standard, aber VERA führt diesen Ship-Basiszweig noch nicht
aus (siehe Restabweichungen). `CrushOverlayExtraForwardTilt` wird nach einem
Overlay-Überrollen zusätzlich auf die Drive-Rate addiert; Standard ist der
Originalwert `0.02`.

`CrushSlowdownMultiplier` begrenzt die Ketten-Geschwindigkeit, nachdem ein
`CrusherAll`-Fahrzeug ein Fahrzeug oder eine Mauer überrollt hat. Der
Typenwert fällt auf `[General]` und dann auf die originalen `0.2` zurück.
`SkipCrushSlowdown` überspringt diese Begrenzung, solange das
Überroll-Verlangsamungsflag gesetzt ist; es ist nicht dasselbe wie ein
Multiplikator von `1.0`. Der Typenwert fällt auf `[General]` und dann auf
false zurück.

Bei ausgeschaltetem Phobos-Schalter bleibt die Basis-Kipprate an das originale
`TiltsWhenCrushes=`-Byte gebunden, und der zusätzliche Overlay-Wert wird
weiterhin bedingungslos addiert, genau wie im Original.

## Native Stellen

Phobos `UnitClass_PerCellProcess_TiltWhenCrushes` bei `0x73B05B` (Länge 6,
Rücksprung `0x73B074`, `src/Ext/Unit/Hooks.Crushing.cpp`) ersetzt das originale
bedingungslose `fadd` von `0.02`. Ist `TiltsWhenCrushes.Overlays` false,
entfällt die Addition; sonst wird `CrushOverlayExtraForwardTilt` addiert.

`UnitClass_OverrunSquare_TiltWhenCrushes` bei `0x741941` (Länge 6,
Rücksprung `0x74195E`) ersetzt den originalen Null-Raten-Test: mit aktivem
Schlüssel wird `CrushForwardTiltPerFrame` bedingungslos geschrieben, mit
deaktiviertem Schlüssel entfällt der Schluss.
`DriveLocomotionClass_WhileMoving_CrushTilt` hakt `0x4B19F7` und `0x4B1A4B`
(Länge `0xD`, Rücksprünge `0x4B1A04` und `0x4B1A58`),
`ShipLocomotionClass_WhileMoving_CrushTilt` hakt `0x6A108D` (Länge `0xD`,
Rücksprung `0x6A109A`); beide ersetzen die originalen
`-0.050000001` / Ship `-0.02`-Schreibwerte. VERA verbindet derzeit nur den
Drive-Zweig; der Ship-Schreibvorgang ist eine Restabweichung. Die Haken
ersetzen die Original-Schreibwerte, steuern aber nur Schluss und Extra; VERA
ergänzt die passende `.Vehicles` / `.Overlays`-Sperre auch am Drive-Basis-
Schreibvorgang, damit ein false-Wert die dokumentierte Bedeutung "kippt nicht"
hat (siehe Restabweichungen).

`DriveLocomotionClass_WhileMoving_CrushSlowdown` bei `0x4B1150` (Länge 9,
Rücksprung `0x4B116B`) und
`ShipLocomotionClass_WhileMoving_CrushSlowdown` bei `0x6A0813` (Länge `0xB`,
Rücksprung `0x6A082E`) ersetzen das originale `min` gegen `0.2` durch
`CrushSlowdownMultiplier`. `SkipCrushSlowdown` hakt `0x4B1146` und
`0x6A0809` (Länge 6) und springt jeweils auf `origin + 0x3C`
(`0x4B1182` und `0x6A0845`), sodass der Begrenzungsschreibvorgang entfällt
und das Foot-Flag gesetzt bleibt.

## Wo VERA20K es besitzt

- `rules/ruleset/general.rs` — die beiden `[General]`-Werte.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — die nullbaren
  Werte pro Fahrzeugtyp.
- `rules/object_type/queries.rs` — die wirksamen Werte und Original-Rückfälle.
- `rules/ruleset/config_hash.rs` — globale und Typwerte gehen in den
  Mehrspieler-Regel-Digest ein.
- `sim/rocking/rocking_state.rs`, `sim/entity_store/rocking.rs` — der
  Original-Ratenschreiber und die Extra-Addition.
- `sim/movement/per_cell.rs` — die Kippschreibvorgänge pro Zelle und die
  bedingungslose Original-Addition.
- `sim/movement/track_host.rs` — Basis-Kippschreiben und Ratenauswahl.
- `sim/movement/drive_locomotion.rs`, `sim/movement/track_speed.rs` — die
  benutzerdefinierte Begrenzung und der Überspring-Zweig.

## Restabweichungen

- VERA20K lehnt einen nicht endlichen `CrushSlowdownMultiplier` und Werte
  außerhalb `0.0..=1.0` ab und fällt auf `0.2` zurück. Phobos liest den rohen
  Double; Werte über `1.0` oder unter `0.0` verhalten sich dort anders. Die
  Begrenzung verhindert, dass fehlerhafte Kartendaten die Geschwindigkeit
  umkehren.
- Der Ship-Basiszweig `0x6A108D` ist nicht angeschlossen: Der Basis-Kipp-
  Schreibvorgang in `track_host` läuft nur für eine bezahlte Drive-Platzierung.
  Ship-Per-Cell-Schlüsse und die Overlay-Extra-Addition lesen die Schlüssel
  weiterhin; nur der Ship-Basiswert `-0.02` fehlt. Für den Ship-Haken gibt es
  noch keine Ausführungs-Referenz in den Fixtures.
- Die Phobos-Haken selbst steuern die Basis-Schreibvorgänge `0x4B19F7` /
  `0x4B1A4B` / `0x6A108D` nicht; sie steuern nur die Extra-Addition bei
  `0x73B05B` und ersetzen den Schluss bei `0x741941`. VERA wendet
  `.Overlays` und `.Vehicles` auch auf diese Basis-Schreibvorgänge an, damit
  ein false-Wert wie dokumentiert "kippt nicht" bedeutet. Das weicht nur dann
  von Phobos ab, wenn der Schlüssel dem originalen `TiltsWhenCrushes=`-Byte
  widerspricht.
- Die Schlüssel werden nur für VehicleTypes gelesen. Die Überrollpfade von
  Mech und Infanterie behalten ihre eigenen Original-Kippschreiber.
- Ohne Phobos schreibt der Per-Cell-Schluss `0x741941` weiterhin den
  Originalwert `-0.05` nur aus null/NaN, unabhängig von `TiltsWhenCrushes=`.
- `SkipCrushSlowdown` wird nur ausgewertet, solange Foot+6B5 gesetzt ist.
  Andere Brems- und Beschleunigungszweige führen weiterhin ihre
  Original-Arithmetik aus.
