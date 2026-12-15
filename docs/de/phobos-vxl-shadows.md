---
layout: default
title: "VXL-Schatten und Voxellicht"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# VXL-Schatten und Voxellicht

Diese Phobos-Funktionsgruppe steckt in jedem Build und schaltet sich mit dem
Phobos-Schalter ein. Sie gibt einem Voxelfahrzeug einen Turmschatten, setzt den
Körperschatten aus mehreren VXL-Abschnitten zusammen, skaliert einen
Luftfahrzeugschatten mit der Flughöhe und lässt ein Spiel das Licht ersetzen,
mit dem jeder Voxel schattiert wird.

```ini
[AudioVisual]
DrawTurretShadow=false            ; Boolean, Standard false
AirShadowBaseScale=0.5            ; Double, Standard 0.5
HeightShadowScaling=false         ; Boolean, Standard false
HeightShadowScaling.MinScale=0.0  ; Double, Standard 0.0
UseFixedVoxelLighting=false       ; Boolean, Standard false
VoxelLightSource=                 ; Float x,y,z, Standard das native Licht

[TECHNOTYPE]                      ; ART-Abschnitt (art.ini / artmd.ini)
TurretShadow=                     ; Boolean, Standard aus DrawTurretShadow
ShadowIndices=                    ; Int-Liste der VXL-Abschnitte
ShadowIndex.Frame=0               ; Int, Standard 0
ShadowIndices.Frame=              ; Int-Liste, Standard -1 (der aktuelle Frame)
ShadowSizeCharacteristicHeight=   ; Nullable Int, Standard die eigene Höhe
```

`TurretShadow` legt die eigene Schablone des Turms und des Rohrs neben den
Körperschatten, in der Ausrichtung ihrer undurchsichtigen Schichten: der Turm in
seiner eigenen, das Rohr in Turmausrichtung und waagerecht, weil die
Schablonenmatrix von VERA keine Rohrdrehung kennt, während Phobos das Rohr vor
dem nativen Abflachen um seinen Drehpunkt neigt. Der ART-Schlüssel überschreibt
den globalen Schalter; ohne Phobos gilt keiner von beiden.

`ShadowIndices` ersetzt den einzelnen `ShadowIndex=`-Abschnitt durch die
gelisteten; der zugehörige `ShadowIndices.Frame=`-Eintrag wählt seinen
HVA-Frame (`-1`, der Standard, ist der Frame, für den der Schatten gezeichnet
wird, bei einem Fahrzeug ohne Körperframe im Schlüssel also Frame 0).
`ShadowIndex.Frame` verschiebt den Frame des einzelnen Abschnitts, den das
Original bei 0 lässt. Die Schablonen aller Abschnitte werden über der Vereinigung
ihrer Ausschnitte zu einem Sprite zusammengesetzt — genau der Raum, den der
native Schablonenpuffer ohnehin hält.

`AirShadowBaseScale` ersetzt die `0.5`, die der native Aufrufer für
Luftfahrzeugschatten in seine Betrachter-Matrix multipliziert. Mit
`HeightShadowScaling=yes` gilt stattdessen
`Max(AirShadowBaseScale ^ (Höhe / Kennhöhe), MinScale)`, wobei die Kennhöhe aus
`ShadowSizeCharacteristicHeight=` kommt, sonst aus `JumpjetHeight=`/`FlightLevel=`
des Typs. Phobos schließt diesen Höhenzweig ab einer Basis von 0.98.

`VoxelLightSource` ist die weltrelative Richtung, aus der jeder Voxel schattiert
wird; sie wird normalisiert und wie bei Phobos über die Voxelkamerasmatrix
(`Matrix3D::VoxelDefaultMatrix`) in den Kameraraum gebracht. Der von Phobos als
Original dokumentierte Wert `0.201,-0.907,-0.362` reproduziert das native
Kameraraumlicht `(-0.5,-0.7071,+0.5)` auf 1e-3 genau, ein Spiel ohne Schlüssel
schattiert also bitgenau wie das Original. `UseFixedVoxelLighting` entfernt den
Vektor `{0, 0, 1}`, den natives `VXL_CalcNormals` vor dem Blinn-Phong-Halbvektor
zum Licht addiert: das Original schiebt das Licht mit Betrachter-+Z nach oben,
der feste Algorithmus nimmt das Licht selbst.

## Native Stellen

`VXL_CalcNormals` schiebt bei `0x00753D86` `{0, 0, 1}` als zweiten Vektor des
Halbvektors; das Licht selbst kommt aus `0x00887470`. Der Schablonenscachetten
läuft über `0x00753F90` (Matrix) und `0x00756860` (Raster); der Aufrufer für
Luftfahrzeuge skaliert das projizierte Viereck bei `0x00707319..0x0070732C` mit
`0.5`. Phobos ersetzt diese Multiplikation durch seinen eigenen Faktor, hakt den
Lichtvektor an der `0x00753D86`-Push-Stelle und ergänzt die Turmschablonen über
`Ext/TechnoType/Hooks.MatrixOp.cpp`.

## Wo VERA20K es besitzt

- `rules/phobos_globals.rs` — die sechs `[AudioVisual]`-Werte, der wirksame
  Luftfahrzeugfaktor und die Höhenformel. Sie bleiben aus dem Regel-Digest
  heraus, weil sie nur das Bild ändern.
- `rules/art_data.rs` — die fünf TechnoType-ART-Werte.
- `rules/ruleset/lookup.rs` — `phobos_turret_shadow`, die eine Antwort, die die
  Atlas-Schichtenliste und beide Zeichenpfade lesen.
- `render/vxl_normals.rs` — `VxlLight`, die Kameraraumquelle und ihr zweiter
  Vektor, durchgereicht an `blinn_phong_pages`/`diffuse_pages`.
- `render/vxl_shadow.rs` — `ShadowSection`, `render_sections` und die
  Vereinigungs-Komposition.
- `render/unit_atlas.rs` — die Abschnittsliste je Modell, der eingebackene
  Schattenfaktor und das Licht des Modells.
- `app/presentation/instances/units.rs` — die Turmschablonenschlüssel, die
  Höhenskalierung beim Zeichnen und der Bildschirmversatz des Turms.

## Restabweichungen

- `TurretShadow` hängt die Turm- und Rohrschablonen neben den Körperschatten.
  Phobos ersetzt den Körperschatten, wenn das originale `UseTurretShadow`-Byte
  gesetzt ist; VERA hat dieses Byte nicht und spielt nur den Anhänge-Pfad.
- `ShadowIndices.Frame=-1` (die Vorgabe) nimmt den Frame, für den der Schatten
  gezeichnet wird; der Schatten-Cache-Schlüssel eines Bodenfahrzeugs trägt
  aber keinen Körperframe (der originale), also liest derartige Einheiten immer
  HVA-Frame null; ein Luftfahrzeugschlüssel trägt den Körperframe, dort folgt
  die Schablone der Animation.
- `ShadowIndices` behält höchstens acht Einträge, die Inline-Kapazität eines
  Modellrecords. Eine längere Liste zeichnet ihre ersten acht Abschnitte. Eine
  Schablone aus mehreren Abschnitten wird zuerst zu einem Sprite zusammengesetzt,
  und die Körpermaskierung schneidet dieses Gesamtbild um die Mitte des ersten
  Abschnitts; Phobos maskiert nur den Abschnitt, der `ShadowIndex=` entspricht.
- Die Höhenformel nutzt `libm::pow`, Phobos eine Padé-Näherung; über den
  Einzelhandels-Höhenbereich liegen beide etwa 1e-3 auseinander.
- Die Höhenskalierung skaliert das projizierte Viereck beim Einbacken in den
  Atlas; bei einer Höhe, die sich pro Frame ändert (Jumpjet), skaliert das
  Zeichnen das gebackene Sprite. Das ergibt eine Nächster-Nachbar-Skalierung der
  Schablone, kein neues Raster in der skalierten Größe. Ein maskierter
  Jumpjet-Schatten tastet die Körpermaskierung weiterhin an der Mitte der
  gebackenen Schablone ab; Phobos tastet sie über die skalierte Matrix ab.
- `ShadowSizeCharacteristicHeight=` ersetzt die eigene Höhe des jeweiligen
  Zweigs: bei einem `Fly`-Luftfahrzeug `FlightLevel=`, bei einer
  `Jumpjet`-Einheit `JumpjetHeight=`, und bei einer Einheit mit anderer
  Fortbewegung die globale `[JumpjetControls] CruiseHeight=` — dieser Zweig
  skaliert über `height - 208` und erst oberhalb von 208 Leptonen. Der Schatten
  einer `Rocket` skaliert nie; Phobos dreht ihn nur.
- Turmschablonen zeichnen nur Bodenfahrzeuge: der abgehobene/Jumpjet-Pfad,
  Gebäude und Luftfahrzeuge behalten ihren Körperschatten allein. Sie werden je
  Ebene in den Atlas eingebacken, die Taste fügt dem Atlas des Typs also eine
  Turm- und eine Rohrschablone hinzu; die Rohrschablone wird einmal bei
  waagerechtem Rohr gebacken, weil die Schablonenmatrix von VERA keine
  Rohrdrehung hat (Phobos neigt sie), und keine der beiden Waffenschablonen
  übernimmt die Körpermaskierung, die Phobos an den Turmdraw übergibt.
- Der Schatten eines deklarierten Modells (`ModelShadowDraw` in `model_units`)
  zeichnet weiter über `ModelDraw` mit dem nativen halben Betrachter;
  `AirShadowBaseScale=`/`HeightShadowScaling=` erreichen diesen Pfad nicht.
- `VoxelLightSource`/`UseFixedVoxelLighting` erreichen den Voxelatlas von
  Einheiten und Gebäuden. Geschosse und Voxelanimationen schattieren weiterhin
  mit dem nativen Licht.
- Ein `TurretShadow`/`VoxelLightSource`-Schlüssel wählt Phobos nur dann allein
  aus, wenn er in der tatsächlich geladenen ART-Datei steht; der Schalter
  erfasst ihn über den ART-Scan neben `IsAnimDelayedBurst`.