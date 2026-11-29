---
layout: default
title: "Optionale Phobos-Seitenleistenpositionen"
lang: de
---

# Optionale Phobos-Seitenleistenpositionen <a id="optional-phobos-sidebar-positions"></a>

[English](../phobos-sidebar-gdi.md) · [简体中文](../zh-CN/phobos-sidebar-gdi.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um die fest codierte Seitenleisten-Koordinatentabelle pro Seite auszuwählen, unabhängig von der SIDE MIX-Grafik.

```ini
[SOMESIDE]                    ; side section in rulesmd.ini
Sidebar.GDIPositions=         ; boolean
```

Die erste Seite in `[Sides]` ist standardmäßig `yes` (GDI-Positionen); Jede andere Seite ist standardmäßig auf `no` (NOD-Positionen) eingestellt und entspricht dem Konstruktor `ArrayIndex == 0` von Phobos `SideExt`. Die Taste ändert nur die Koordinaten von Tab, Cameo, Reparieren/Verkaufen, oberer Taste, Bildlauf und Power-Leiste; Das SIDE MIX-Design und die Chromhöhen der Seite folgen weiterhin dem Seitenthema.

Quelle: `SideExt::Sidebar_GDIPositions` und `SideExt::Initialize` (`src/Ext/Side/Body.cpp`); Haken `0x534FA7` (`Prep_For_Side`), `0x652EAB` (Radar), `0x6A5090`/`0x6A51E9` (Seitenleistenpositionen/GUI) und `0x63FB5D`/`0x6403DF` (Powerleiste) in `src/Ext/Side/Hooks.SidebarGDIPositions.cpp`.

## Das Radar <a id="the-radar"></a>

`RadarClass::Init_For_House @ 0x00652E90` liest das gleiche Flag und verzweigt bei `0x00652EB9`. Beide Arme schreiben MapAreaX 16 (`0x00652ECF`, `0x00652F13`); Sie unterscheiden sich nur in den beiden oberen Tasten, DIPLOBTN bei Form X + `0xB` / `0xE` und OPTBTN bei Form X + `0x53` / `0x56`, obere Form Y + `4` / `5`. Die Radarapertur (MapAreaX 16, MapAreaY 49 ab `One_Time @ 0x00652CF0`) ist für beide Tabellen gleich; `RebuildRadarSurfaces` (`0x006546FD`) und `RadarClass::Draw` (`0x00653427`) platzieren das Bild daraus.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` – `side_gdi_positions`, lesen Sie den Abschnitt jeder Seite in der Befehl `[Sides]`, mit dem Standard- und Konfigurations-Hash der ersten Seite.
- `ui/sidebar/layout_spec.rs` – `for_theme_and_positions`, wodurch das Kunstthema von der GDI/NOD-Koordinatenauswahl getrennt bleibt.
- `app/presentation/sidebar_render.rs` – löst die aktive Seite über den vorhandenen Theme-/Seitenbesitzer auf und installiert das gewählte Layout.

## Reste <a id="residuals"></a>

- Der Stil folgt der konfigurierten Seite; Durch einen Seitenwechsel während des Spiels wird die Seitenleiste anhand des vorhandenen Themenübergangs neu erstellt.
