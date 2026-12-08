---
layout: default
title: "WebM-Filme"
lang: de
---

# WebM-Filme

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA spielt eine WebM-Datei (AV1-Video, Opus-Audio) anstelle eines Bink-Films
gleichen Namens ab. gamemd spielt nur Bink. Ein Paket nutzt das, um die Filme stark
zu verkleinern: Die Retail-Filmarchive enthalten 1.056 MB Bink; als WebM brauchen
sie 270 MB.

Das Originalspiel hat keine `.webm`-Dateien, mit Retail-Daten ändert sich also
nichts.

## Benennung und Suche

Der Ersatz für `NAME.BIK` ist `NAME.webm`, gesucht dort, wo das Spiel seine anderen
Dateien findet: lose im Spiel- oder Mod-Ordner oder in einem beliebigen MIX-Archiv,
das das Spiel einbindet. Namen sind nicht groß-/kleinschreibungssensitiv. Zuerst
wird der Ersatz gesucht; fehlt er, lässt er sich nicht parsen oder lässt sich sein
erstes Bild nicht dekodieren (zum Beispiel AV1, das nicht 8-bit 4:2:0 ist), spielt
die Bink-Datei, und ohne Bink-Datei dieses Namens wird der Film übersprungen. Das
gilt für Vollbildfilme (Intro, Kampagnen-Briefings, Vorschauen) und Radarfilme.
Die im Hauptmenü loopenden `ra2ts_l.bik`/`ra2ts_s.bik` spielen weiterhin nur aus
Bink.

Yuris Rache und Red Alert 2 liefern unterschiedliche Filme unter gleichen Namen
(`S01_F00E.BIK` in `movmd03.mix` ist nicht der Film in `MOVIES02.MIX`), und das
Spiel bindet je nach Edition die eine oder die andere Filmarchiv-Familie ein. Also
nach Archiv konvertieren: `tools/movies_webm.py` schreibt ein `movmd03.mix`,
`MOVIES01.MIX` und `MOVIES02.MIX`, deren Einträge die der Originale sind, wobei
jedes `NAME.BIK` durch `NAME.webm` ersetzt ist; an die Stelle der Originale legen.

## Die Dateien

Eine Videospur, `V_AV1`, 8-bit 4:2:0, mit Frame-Dauer (ffmpeg schreibt sie);
optional eine Mono- oder Stereo-`A_OPUS`-Spur. Blöcke müssen ungelaced sein, wie
`ffmpeg -f webm` sie schreibt. Alles, was der Bink-Film tut, geschieht weiterhin:
Untertitel nach Frame-Nummer, die Frame-Uhr, Überspringen, Looping und das Ende
des Films. Opus-Audio wird mit 48 kHz bis zu 750 ms vor dem Bild dekodiert, etwa
so weit voraus, wie eine Bink-Datei ihr Audio verschränkt.

```
ffmpeg -i A00_F00E.bik -map 0:v:0 -map 0:a:0 -c:v libsvtav1 -preset 4 -crf 30 \
  -pix_fmt yuv420p -fps_mode passthrough -c:a libopus -b:a 96k -f webm A00_F00E.webm
```

`python3 -m tools.movies_webm` macht das für jeden Film eines Spielordners
(`--game-dir`, `--out`); siehe dessen Docstring.

## Decoder

AV1 wird von `rav1d` dekodiert, dem Rust-Port von dav1d, ohne Assembly gebaut:
reines Rust auf jeder Plattform, etwa 150 Frames pro Sekunde für einen
800x600-Film auf einem Apple-M-Series-Kern (Filme laufen mit 15). Der Browser-Build
hat keinen AV1-Decoder: Er öffnet nie eine `.webm`-Datei und spielt den Bink-Film.
Eine mit `tools/movies_webm.py` konvertierte Installation, deren Archive die
`.webm`-Dateien anstelle der `.BIK`-Dateien enthalten, spielt im Browser daher
keine Filme.

## Online-Spiel

Filme sind reine Darstellung. Die `.webm`-Dateien eines Mods bleiben, wie seine
`.bik`-Dateien, aus dem Mod-Vergleich zwischen Spielern heraus.
