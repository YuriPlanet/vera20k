---
layout: default
title: "Optionale Phobos-Seitenleistenpositionen"
lang: de
---

# Optionale Phobos-Seitenleistenpositionen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

In Phobos lässt sich die Position der Seitenleistenelemente für jede Seite unabhängig von der SIDE-Grafik wählen. VERA20K unterstützt diese Einstellung noch nicht.

```ini
[SOMESIDE]                    ; side section in rulesmd.ini
Sidebar.GDIPositions=         ; boolean
```

Die erste Seite in `[Sides]` ist standardmäßig `yes` (GDI-Positionen); jede andere Seite ist standardmäßig `no` (NOD-Positionen) und entspricht dem Konstruktor `ArrayIndex == 0` von Phobos `SideExt`. Die Taste ändert nur die Koordinaten von Tab, Cameo, Reparieren/Verkaufen, oberer Taste, Bildlauf und Power-Leiste; das SIDE MIX-Design und die Chromhöhen der Seite folgen weiterhin dem Seitenthema.

Quelle: `SideExt::Sidebar_GDIPositions` und `SideExt::Initialize` (`src/Ext/Side/Body.cpp`); Haken `0x534FA7` (`Prep_For_Side`), `0x652EAB` (Radar), `0x6A5090`/`0x6A51E9` (Seitenleistenpositionen/GUI) und `0x63FB5D`/`0x6403DF` (Stromleiste) in `src/Ext/Side/Hooks.SidebarGDIPositions.cpp`.

## Das Radar

`RadarClass::Init_For_House @ 0x00652E90` liest das gleiche Flag und verzweigt bei `0x00652EB9`. Beide Zweige schreiben MapAreaX 16 (`0x00652ECF`, `0x00652F13`); Sie unterscheiden sich nur in den beiden oberen Tasten, DIPLOBTN bei Form X + `0xB` / `0xE` und OPTBTN bei Form X + `0x53` / `0x56`, obere Form Y + `4` / `5`. Die Radarapertur (MapAreaX 16, MapAreaY 49 von `One_Time @ 0x00652CF0`) ist für beide Tabellen gleich; `RebuildRadarSurfaces` (`0x006546FD`) und `RadarClass::Draw` (`0x00653427`) platzieren das Bild daraus.

## Hinweise zum inaktiven Code

Der unten beschriebene Code ist im aktuellen Spiel inaktiv. Er lässt sich weder über eine Startoption noch über eine Karte aktivieren.

- `rules/ruleset.rs` – `side_gdi_positions`, lesen Sie aus dem Abschnitt jeder Seite in der Reihenfolge `[Sides]`, mit dem Standard- und Konfigurations-Hash der ersten Seite.
- `ui/sidebar/layout_spec.rs` – `for_theme_and_positions`, wodurch das Kunstthema von der GDI/NOD-Koordinatenauswahl getrennt bleibt.
- `app/presentation/sidebar_render.rs` – löst die aktive Seite über den vorhandenen Theme-/Seitenbesitzer auf und installiert das gewählte Layout.

## Kompatibilitätshinweise

- Der Stil folgt der konfigurierten Seite; Durch einen Seitenwechsel während des Spiels wird die Seitenleiste anhand des vorhandenen Themenübergangs neu erstellt.
