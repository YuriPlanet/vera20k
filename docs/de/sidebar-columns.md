---
layout: default
title: "Spalten der Build-Liste in der Seitenleiste"
lang: de
---

# Spalten der Build-Liste in der Seitenleiste <a id="sidebar-build-list-columns"></a>

[English](../sidebar-columns.md) · [简体中文](../zh-CN/sidebar-columns.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


`[VERA] SidebarColumns=` wählt aus, wie viele Build-Bilder eine Seitenleistenzeile enthält. gamemd legt zwei ab (GetVisibleSlotCount `0x006AC430` zählt `2 * rows`), und VERA kann drei bis fünf innerhalb derselben 168-Pixel-Seitenleiste ablegen, indem es die Zellen verkleinert. Dies ist ein VERA-Anzeigemodus: `sim/` liest ihn nie, daher sind Speicherungen, Wiedergaben, Netzwerksynchronisierung und die KI nicht betroffen.

Legen Sie es unter **Optionen → Benutzeroberfläche → Seitenleistenspalten** fest. Es gilt sofort und wird als `[VERA] SidebarColumns=` in `VERA.INI` gespeichert; Der Profilschreiber speichert den Schlüssel erneut mit den anderen `[VERA]`-Werten, und auch das direkte Bearbeiten der Datei funktioniert.

| Wert | Spalten |
|---|---|
| `2` (Standard) | Gamemds eigenes Layout: 60x48 Cameos, 63 Pixel voneinander entfernt (64 auf dem sowjetischen Tisch). |
| `3` | 39x31 Cameo-Auftritte mit einem Abstand von 42 Pixeln. |
| `4` | 28x23 Cameos mit einem Abstand von 31,5 Pixeln. |
| `5` | 22x18 Cameo-Auftritte im Abstand von 25 Pixeln. |

Ein Wert, den dieser Build nicht kennt, lautet `2`, sodass eine handbearbeitete Datei die Liste niemals in einem Layout neu zeichnet, das der Build nicht messen kann.

## Wie die Zellen die Breite teilen <a id="how-the-cells-share-the-width"></a>

Die beiden ursprünglichen Spalten behalten die Spanne bei, die sie einnehmen – `2 * ColumnWidth`, 126 Pixel in der zugehörigen Tabelle – und jede weitere Spalte nimmt einen gleichen Anteil davon ein. Jeder Cameo-Auftritt und seine Reihe werden um den gleichen Faktor verkleinert, sodass das Raster die Proportionen des Originals beibehält und innerhalb der Breite der Seitenleiste bleibt. Die Seitenleiste, das Schlachtfeld, das Radar und der Befehlsleiste bewegen sich nicht.

Bei einer Höhe von 1080 Pixeln enthält der Streifen dann etwa 25, 35 und 45 Zeilen für drei, vier und fünf Spalten, sodass auf einem Bildschirm ungefähr 75, 140 und 225 Einträge anstelle der ursprünglichen 32 angezeigt werden. Die Bildlauftasten, die Kapazität und das Rad folgen dem neuen Raster, da sie bereits `rows * columns` zählen.

## Die Schaltflächenrahmen der Zeile <a id="the-rows-button-frames"></a>

SIDE2, der Zeilenhintergrund, ist eine 168x50-Bitmap, die die beiden Schaltflächenrahmen des Originals darstellt: einen 22-Pixel-Feldrand, zwei 63-Pixel-Zellen und einen 20-Pixel-Rand. Wenn Sie dieses Paar auf eine größere Zahl ausdehnen, werden die Frames gestaucht und es bleiben immer noch zwei davon übrig, sodass VERA oberhalb von zwei Spalten aufhört, die ganze Zeile zu zeichnen. Es schneidet eine Zelle aus der Grafik aus und zeichnet sie einmal pro Spalte, skaliert mit dem Cameo, das sie enthält, und malt dann die beiden Kanten des Panels wieder in ihrer eigenen Breite. Die Umrandung verläuft durchgehend und jedes leere Feld erhält einen eigenen Rahmen; Beim zweispaltigen Layout wird weiterhin die unberührte Zeilenbitmap gezeichnet.

## Was es kostet <a id="what-it-costs"></a>

Ein Cameo ist eine 60x48-Bitmap und wird daher in diesen Größen neu abgetastet. In drei Spalten sind noch die Bilder und die Preiszeile zu lesen; Bei fünf Spalten ist ein Bild 22 x 18 groß und die Beschriftung „Bereit“ hat keinen Platz. Wählen Sie also die Anzahl aus, die Sie tatsächlich anstreben können. Hover-Umrisse, Klicks, Tooltips und Uhren folgen den kleineren Zellen.

Bei der Größe „Große Seitenleiste“ zeichnet die Seitenleiste mit ihren eigenen 1,5-fachen Pixeln und kopiert sie 1:1, sodass eine Zelle in der Größe gezeichnet wird, die im Rahmen angezeigt wird: Ein dreispaltiges Cameo ist eine 58,5-Pixel-Zelle, keine 39-Pixel-Zelle, die nachträglich vergrößert wird. Die Bilder bleiben so scharf, wie es die Größe der Seitenleiste zulässt, anstatt ein zweites Resampling zu durchlaufen.

## Mit ``veraui.ini` <a id="with-verauiini"></a>

Das `[Layout.Cameos] Columns=` eines Mods legt immer noch das Raster fest; Die Wahl des Spielers wird nach dem Layout angewendet und bestimmt die Zählung anhand der Spanne, die das Layout lässt. `2` lässt die eigenen Nummern eines Layouts in Ruhe. Das `ColumnWidth=` des Mods wird als Quelle des Spans berücksichtigt, sodass ein Layout, das seine Spalten bereits einschränkt, kleinere Zellen anstelle von Überlappungen ergibt.

## Reste <a id="residuals"></a>

- Eine Aufnahme behält zwei Spalten bei, sodass die Bilder reproduzierbar bleiben.
- Die Sprite-Anzahl folgt dem sichtbaren Raster: Ein 1080-Pixel-Bildschirm zeichnet etwa 75, 140 und 225 Cameos für drei, vier und fünf Spalten, im Vergleich zu den ursprünglichen 32. Jedes ist eine Instanz, und keine wird aufgrund ihrer Größe ausgesondert. Oberhalb von zwei Spalten kostet der Zeilenhintergrund `columns + 2` Stück pro Zeile statt einem – etwa 125, 190 und 287 für den gesamten Streifen bei 1080 Pixeln.
