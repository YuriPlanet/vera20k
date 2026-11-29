---
layout: default
title: "Optionale Erweiterungen für den Ares-Zufallskartengenerator"
lang: de
---

# Optionale Erweiterungen für den Ares-Zufallskartengenerator <a id="optional-ares-random-map-generator-extensions"></a>

[English](../ares-rmg.md) · [简体中文](../zh-CN/ares-rmg.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ares 3.0 (`Misc/RMG.cpp`) erweitert den Zufallskartendialog, fügt städtische Gebiete zu generierten Karten hinzu und behebt drei Generatorfehler. Jeder Build tut dies, wenn Ares.dll geladen wird: Das Spiel wird auf die Ares-Art gelesen, da ein ausgewählter Mod, der `ares.mix` oder das [Ares setting](ares.md#the-ares-setting) On ausliefert, es schafft. Andere Spiele ignorieren die Tasten unten und behalten den Standarddialog und den Standardgenerator bei.

```ini
; RMGMD.INI, read on the process's first RMGMD.INI read only
[General]
GenerateUrbanAreas=no   ; the Urban Areas box's first value

[Urban]
Structures=CABUNK01,CABUNK02,CAARMY01,CAARMY02,CAARMY03,CAARMY04,CACHIG03,CANEWY01,CANEWY14,CANWY09,CANWY26,CANWY25,CATEXS07
Infantry=CIV1,CIV2,CIV3,CIVA,CIVB,CIVC
Vehicles=TRUCKA,TRUCKB,COP,EUROC,SUVW,SUVB,FTRK,AMBU
```

Die Listen werden nur durch Kommas getrennt (`VectorNames::Tokenize`): Leere Einträge verschwinden und Leerzeichen bleiben in den Namen. Retail `RMGMD.INI` legt keinen dieser Schlüssel fest, daher gelten die oben genannten Standardwerte.

## Was es bewirkt <a id="what-it-does"></a>

- Die Landschaftsformliste beginnt mit „Archipel“ und die Theaterliste erhält „Wüste nach Schnee“. VERA's Urban folgt ihnen.
- Das Feld „Städtische Gebiete“ aktiviert städtische Gebiete. „Surprise Me“ wählt die Landschaftsform aus, dann setzt das Theater aus den aufgelisteten Einträgen das Kästchen auf den unteren Teil einer rohen Hauptziehung und zieht dann den Rest, wie es bei „Stock“ der Fall ist.
- Wenn die Box eingestellt ist, erhält eine generierte Karte direkt nach dem Zurücksetzen der Region bis zu zehn Versuche in einem Stadtgebiet. Jeder baut einen gepflasterten Bezirk mit 100 bis 2000 Zellen auf, legt Ost-West-Straßen und dann Nord-Süd-Straßen mit Kreuzungen und Mittelstreifen an, platziert neutrale `[Urban] Structures` auf gepflastertem Boden, ein bis fünf neutrale `[Urban]` Infanterie- oder Fahrzeugeinheiten und gepflasterte Plätze.
- Korrekturen, in jedem Spiel die Ares-Methode lesen, außer im letzten, das jedes Spiel benötigt:
  - Ein niedriges Brückendeck, das länger als breit ist, wird ohne `ValidateLowBridgeDeckArea` platziert.
  - Brücken- und städtische Straßenenden nehmen immer das Straßenendstück ein; Die Münze, die ein gerades Straßenstück eintauschen könnte, wird nie gezogen.
  - Ein Theater ohne `[General] Medians=` (SNOWMD.INI) liest Tileset 71, seine gepflasterten Straßenstücke. Dadurch ändern sich auch die Pave LAT-Ausnahmen jeder Schneekarte, ob generiert oder nicht.

## Haken <a id="hooks"></a>

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| `0x545904` | `1006A920` | IsometrischeTileTypeClass_CreateFromINIList_MediansFix | Portiert: `map/theater.rs` `medians_ordinal` |
| `0x58FA51` | `1006ADB0` | RMG_PlaceWEBridge | Portiert: `rmg/phases/bridge_deck.rs` `unvalidated_axis` |
| `0x58FE7B` | `1006AD90` | RMG_PlaceNSBridge | Portiert: gleich |
| `0x58FBDD` | `1006AD50` | RMG_FixPavedRoadEnd_Bridges_East | Portiert: `bridge_deck.rs` `stamp_end` |
| `0x58FCC6` | `1006AD80` | RMG_FixPavedRoadEnd_Bridges_West | Portiert: gleich |
| `0x59000E` | `1006AD60` | RMG_FixPavedRoadEnd_Bridges_North | Portiert: gleich |
| `0x5900F7` | `1006AD70` | RMG_FixPavedRoadEnd_Bridges_South | Portiert: gleich |
| `0x596786` | `1006A9C0` | MapSeedClass_DialogFunc_SurpriseMe | Portiert: `rmg/randomize.rs` `randomize_from_combos` |
| `0x596C81` | `1006A940` | MapSeedClass_DialogFunc_GetData | Portiert: Die Box ist `RmgOptions::urban_areas` selbst (`toggle_urban_areas`) |
| `0x5971EA` | `1006A980` | MapSeedClass_DialogFunc_SetData | Portiert: gleich; Der Dialog zeichnet das Feld |
| `0x596FFE` | `1006ACF0` | RMG_EnableArchipelago | Portiert: `ui/skirmish_shell/state/random_map_setup.rs` Liste |
| `0x5970EA` | `1006AD10` | RMG_EnableDesert | Portiert: gleich |
| `0x5982D5` | `1006ABF0` | MapSeedClass_LoadFromINI | Portiert: `rmg/settings.rs`, einrasten in `app/frontend/skirmish_session.rs` |
| `0x598FB8` | `1006ABD0` | MapSeedClass_Generate_UrbanAreas | Portiert: `rmg/pipeline.rs` Stufe `UrbanAreas`, `rmg/phases/urban_areas.rs` `run` |
| `0x5A5C6A` | `1006AA90` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNE | Portiert: `urban_areas.rs` `place_paved_roads` |
| `0x5A5D6F` | `1006AAC0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSW | Portiert: gleich |
| `0x5A5F6A` | `1006AAA0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNW | Portiert: `urban_areas.rs` `place_north_south_road` |
| `0x5A6464` | `1006AAB0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSE | Portiert: gleich |
| `0x5A65CA` | `1006ABA0` | MapSeedClass_Generate_PlaceUrbanStructures_Start | Portiert: `urban_areas.rs` `place_structures` |
| `0x5A6619` | `1006AB70` | MapSeedClass_Generate_PlaceUrbanStructures_Loop | Portiert: gleich |
| `0x5A66B0` | `1006AB90` | MapSeedClass_Generate_PlaceUrbanStructures_SanityCheck | Portiert: gleich |
| `0x5A6998` | `1006AAD0` | MapSeedClass_Generate_PlaceUrbanFoots | Portiert: `urban_areas.rs` `place_foots` |

`0x5FED00` (OverlayTypeClass_GetRadarColor, `1006ACC0`) ist nicht Teil dieser Kette; siehe [remaining work](ares-remaining.md).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `map/rmg/phases/urban_areas.rs` Ports GameMd's Urban Pass, der Stock Generate niemals aufruft: `0x005A5020` (Fahrer), `0x005A5360` (Flächenwachstum), `0x005A7640` (Grenzen), `0x005A5B50` (Straßen, mit `0x005A6D80`, `0x005A7070`, `0x005A76E0` und `Tile_Is_Median @ 0x00486730`), `0x005A6510` (Strukturen), `0x005A6920` (Fuß), `0x005A78D0` mit `0x005A7B40` (Plätze). Die Override-Bytes von `AreaIsPavedClear @ 0x005A7250` befinden sich in `phases/area.rs`.
- Der städtische Switch ist `RmgOptions::urban_areas` und wird als `UrbanAreas=` (ein VERA-Schlüssel) in den Seed geschrieben, sodass die Startregeneration und jeder Netzwerk-Peer dieselbe Karte generieren. Ein Seed ohne Schlüssel benötigt `GenerateUrbanAreas=`.
- Städtische Gebäude, Infanterie und Fahrzeuge werden nach den Brückenhütten und Technikgebäuden als neutrale Einheiten ausgegeben; Jeder Konstruktor ist eine `RmgConstructionPhase::UrbanAreas` Trace-Zeile, die als ein Szenario-Wort wiedergegeben wird. Sie folgen VERAs eigenen Städten (`phases/urban.rs`, `VeraUrban=`), einer separaten Erweiterung, die möglicherweise auf derselben Karte läuft.
- `rules/native_processing.rs` `registers_urban_type` beantwortet die Typsuche; `rmg/tech_catalog.rs` `resolve_ares_urban` löst die Listen auf, mit Fußabdrücken von Kunstwerken `Foundation=` wie den Technikgebäuden.
- Das Feld „Stadtgebiete“ des Dialogs ist `RandomMapSetupControl::UrbanAreas5000` im Ressourcenrecht von Ares, mit `GUI:UrbanAreas` und `STT:RMGUrbanAreas`. In der erweiterten Ansicht von VERA wird dort der siebte Schieberegler platziert, sodass das Feld nur in der Basisansicht angezeigt wird.

## Reste <a id="residuals"></a>

- Ares nennt `0x005A5020` mit ESI als `this`. Bei `0x598FB8` ist ESI die Region, in der die freie Schleife gerade gelöscht wurde (`operator new(0x50)`), daher wird die städtische Anzahl `+0x60` aus dem Heap-Speicher hinter diesem Block gelesen. VERA liest `MapSeed+0x60` (UrbanPresence), die Quellennamen des Empfängers Ares. Mit diesem Empfänger ist der unbefestigte Zweig (`0x005A89D0`, `0x005A82E0`, `0x005A8720`) nicht erreichbar: Präsenz 0 ergibt ein Ziel von 0, jede andere Präsenz übernimmt den städtischen Zweig. Eine Gebirgskarte (UrbanPresence 0 aufgrund ihrer Reichweite) und jede andere Karte, die eine Präsenz von 0 hat, erhalten also kein städtisches Gebiet. Häufigkeit: jede Stadtkarte; Die Zählung ist im einheimischen Ares undefiniert.
- Ares‘ Fußtipps zeichnen den Mainstream des Prozesses. Die Vorschau des Dialogs bewirkt dasselbe. Die Launch-Regeneration zieht einen Main-Stream, der mit dem Match-Seed gesetzt ist, so wie VERAs Launch-Seed den Main, aber der eigene Main-Stream des Matches wird nach diesen Draws nicht fortgesetzt. Auswirkung: Die Hauptauslosungen (Präsentation) nach dem Start werden um die Fußzahl von der nativen Auslosung abgesetzt.
- Ein `[Urban]` Fußname, der kein Typ ist, hinterlässt natives Ares mit einem Nullobjekt, das an seiner ersten geeigneten Zelle nach dem gegenüberliegenden Zeichnen dereferenziert wird (ein Absturz); VERA gibt die gleichen Draws aus und überspringt diesen Fuß.
- Gebäude und Fuß `Put` werden nach den lokalen Toren übernommen, wie bei den technischen Gebäuden (Generate hält ScenarioInit). Füße werden in Unterzelle 0 ausgegeben, die Zellmitte verwendet `Put`.
- Das Strukturtor liest den Felslandtyp der letzten vollständigen Neuberechnung vor dem Start; Spätere Stempel aktualisieren es nicht wie bei Native.
- Das Kontrollkästchen wird als Eigentümer-Draw-Kontrollkästchen der Shell gezeichnet. Die Dialogressource von Ares fragt nach einer flachen Win32-Box (`BS_AUTOCHECKBOX | BS_FLAT`). Durch das Umschalten wird die Vorschau weder neu gestartet noch ungültig gemacht, wie es bei „nativ“ der Fall ist. Daher behält „Use Map“ nach dem Umschalten die vorherige Vorschau bei, während der Start mit dem neuen Wert neu generiert wird.
- Native Ares hält den Switch-Prozess global, sodass seine Netzwerkkollegen anderer Meinung sein können. Der Seed-Key von VERA hält sie auf dem Laufenden, und der effektive Network Digest (`map::source::effective_network_map_digest`) deckt dies ab.
- Urban Foot-Konstrukteuren wird wie für die Gebäude jeweils ein Szenariowort (TechnoClass `0x006F3254`) berechnet. Die Konstrukteure der Infanterie (`0x00517A50`, `0x00517CC0`), der Einheit (`0x007353C0` und ihre direkten Anwärter) und des Fußvolks (`0x004D31E0`) zeichnen nichts anderes; Der Fußpfad `Put` (`0x0051DFF0`, `0x004D7170`) wurde nicht für Zeichnungen verfolgt.
