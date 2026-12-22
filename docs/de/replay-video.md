---
layout: default
title: "Replay als Video"
lang: de
---

# Replay als Video

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`--replay-video` rendert ein aufgezeichnetes Replay mit dem normalen
Spielrenderer und streamt die zusammengesetzten Frames an ffmpeg. Es ist ein
VERA20k-Werkzeugmodus, kein Retail-Schalter und keine Gameplay-Funktion: Keine
Regel, kein INI-Schlüssel und keine Netzwerknachricht ändert sich. Der Renderer
wird nur mit dem Feature `video` kompiliert, daher enthalten die Standard- und
Auslieferungsbinaries nichts davon:

```sh
cargo build --features video --bin vera20k
vera20k --replay-video \
  --replay replays/replay_tick20000_1795269539.vrep \
  --ra2-dir /path/to/ra2 \
  --out /path/to/match.mp4
```

Das Replay muss ein eigenständiges Diagnoseprotokoll mit einem `startup`-Block
und einem abgeschlossenen Endpunkt sein — dieselbe Anforderung wie beim
sichtbaren `--replay`-Start und `--replay-verify`. Reine Diagnoseabschnitte
lassen sich nicht rekonstruieren und werden abgelehnt. Die aufgezeichnete Karte
wird neben dem Replay (oder eine Ordner-Ebene darüber) gesucht und muss mit dem
SHA-256 des Startblocks übereinstimmen; andernfalls wird der Maps-Ordner der
Retail-Installation verwendet.

## Optionen

| Option | Standard | Bedeutung |
|---|---|---|
| `--replay <file>` | erforderlich | Das zu rendernde Replay, `.json` oder `.vrep`. |
| `--ra2-dir <dir>` | erforderlich | Retail-Installation mit den Regeln und Grafiken, gegen die das Replay aufgezeichnet wurde. `RA2_DIR` wird in diesem Modus nicht gelesen. |
| `--out <new.mp4>` | erforderlich | Absoluter Pfad zu einer neuen MP4. Eine vorhandene Datei wird nie überschrieben. Muss außerhalb eines Quellcode-Checkouts liegen. |
| `--width <px> --height <px>` | `1920 x 1080` | Größe des verborgenen Fensters und des Videos. Beide müssen gerade und höchstens 8192 sein. |
| `--every <ticks>` | `3` | Aufgezeichnete Ticks zwischen den behaltenen Frames. Die Ausgaberate ist die Tick-Rate des Replays geteilt durch diesen Wert (45 Hz / 3 = 15 fps). Muss die Tick-Rate des Replays exakt teilen, damit Audiospur und Bilder nicht auseinanderdriften. |
| `--max-ticks <n>` | ganzes Replay | Nach `n` aufgezeichneten Ticks anhalten, für eine schnelle Prüfung. |
| `--ffmpeg <program>` | `ffmpeg` | Encoder-Programm. Muss rohe BGRA-Frames auf stdin annehmen. |
| `--full-map` | aus | Die gesamte spielbare Karte in jedem Frame abbilden, statt der aufgezeichneten Kamera zu folgen. Benötigt einen Zoom unter der Mausrad-Untergrenze des Spiels, den nur dieser Werkzeug-Build erlaubt. |
| `--hide-ui` | aus | Seitenleiste, Kommandoleiste, Minimap, Meldungen und andere bildfeste HUD-Elemente weglassen. |
| `--hide-cursor` | aus | Den Software-Cursor im Spiel weglassen. Kombinierbar mit `--hide-ui`. |

Der Encoder erhält kompakte BGRA8-Frames über denselben GPU-Rücklesepfad wie
die Shell-Captures und kodiert H.264 mit `yuv420p` und
`-movflags +faststart`. Jeder Frame trägt ein Wasserzeichen über der unteren
Kommandoleiste des Spiels: `VERA20K v<version> | https://github.com/YuriPlanet/vera20k`
in der ersten Zeile und `replay: <Dateiname>` in der zweiten. Es wird vom
`drawtext`-Filter von ffmpeg mit den bereits im Engine-Paket enthaltenen
Schriften gezeichnet — Noto Sans bzw. Noto Sans CJK, wenn der Dateiname nicht
ASCII ist. Schrift und Text liegen in einem privaten temporären Ordner, der
nach dem Encoding entfernt wird; ein Name mit Anführungszeichen oder
Doppelpunkten kann nicht in den Filtergraphen entweichen. Das gewählte `ffmpeg`
muss daher `drawtext` (libfreetype) enthalten. Ein fehlender Filter lässt den
Lauf fehlschlagen, statt still ein Video ohne Wasserzeichen zu erzeugen.

`ffmpeg` ist nur eine Laufzeitabhängigkeit: Es wird beim Start des Laufs
aufgelöst, nicht zur Buildzeit. Ein fehlender oder fehlschlagender Encoder
beendet den Lauf mit einem Fehler; die unvollständige MP4 bleibt zur Prüfung
liegen.

Das Replay-JSON enthält Befehle und Zustands-Hashes, keinen Ton. Die Audiospur
des Videos wird aus dem Spiel selbst aufgezeichnet: Bei einem Capture-Lauf
wechseln die SFX- und Theme-Player vom physischen Gerät zu rodio-Offline-Mixern,
und das PCM, das sie während des Replays tatsächlich abspielen, wird
aufgezeichnet und in die MP4 gemuxt. Der Audiodienst wird von der virtuellen
Tick-Uhr des Replays getrieben, sodass die aufgezeichnete Spur dieselbe
Zeitachse wie das Video nutzt, auch wenn das Rendern langsamer als Echtzeit
läuft. Sowohl die Uhr als auch die Anzahl der PCM-Frames pro Tick werden aus
der exakten Tick-Anzahl und Tick-Rate abgeleitet, nicht aus `1000 / tick_hz`,
auf ganze Millisekunden abgeschnitten, damit Audiospur und Frames von Anfang bis
Ende ausgerichtet bleiben. Existierte beim Start keines der Ausgabegeräte,
bleibt der Lauf stumm. Das gewählte `ffmpeg` muss außerdem AAC-Encoding und
rohe `f32le`-Eingabe unterstützen.

Für ein vollständiges Replay prüft der Lauf die aufgezeichneten Zustands-Hashes
über den Produktions-Cursor `ReplayPlayback`, nachdem der letzte Frame
zurückgelesen und bevor der Encoder geschlossen wird, und protokolliert dann
Anzahl der Checkpoints, letzten Tick und finalen Zustands-Hash. Eine Abweichung
beendet den Lauf, statt still ein Video eines anderen Matches zu erzeugen. Eine
`--max-ticks`-Vorschau endet vor dem aufgezeichneten Endpunkt und hat daher
keine Endpunktprüfung.

## Prüfungen

`video` ist eine registrierte Capability ([capabilities.md](capabilities.md)),
daher kompiliert der tägliche Capability-Lauf sie. Die fokussierten Tests
benötigen das Feature und die App-Testgruppe:

```sh
python -m tools.capability_tests build video
python -m tools.cargo_run -- test -p vera20k --lib --features video,tests-app app::diagnostics::replay_video::
```
