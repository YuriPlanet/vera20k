---
layout: default
title: "VERA20k-Kartenformat"
lang: de
---

# VERA20k-Kartenformat

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Für Leute, die Karteneditoren und Kartentools schreiben. Eine VERA20k-Karte ist eine gewöhnliche Yuri's Revenge-Kartendatei (`.map`, `.yrm` oder `.mmx`). VERA20k liest jede Karte, die das Originalspiel liest, auf die gleiche Weise. Es unterstützt auch größere Karten, mehr als acht Spieler und Schneekarten mit VERAs gebündeltem zerbrechlichem Eis. Die Werte der Karte wählen diese Features aus.

Wenn Sie eine Karte nur von Hand erstellen möchten, ist [Modding VERA20k](modding.md#add-a-map) kürzer.

## Welche Karten spielen noch im Originalspiel?

Eine Karte wird in beiden Spielen gespielt, wenn:

- die Breite plus Höhe in `[Map] Size=` beträgt 512 oder weniger,
- es hat höchstens acht Startwegpunkte (0 bis 7) und
- sein bemaltes Gelände existiert im Originalspiel.

Für Karten, deren Größe oder Spielerbeschränkung überschritten wird, und für Karten, die die Eiskacheln von VERA verwenden, ist VERA20k erforderlich.

## Gebündeltes Eis für Schneekarten

`[Map] Theater=SNOW` mit `VeraIce=yes` wählt VERAs Eisplättchen für diese Karte aus. Verwenden Sie `[Basic] NewINIFormat=4`. Schreiben Sie gewöhnliche elf Byte lange `IsoMapPack5`-Zellendatensätze mit der 32-Bit-Little-Endian-Kachelnummer bei Byte-Offset 4, der Unterkachel 0 bei Offset 8, der Höhe bei Offset 9 und dem Eiswachstums-Flag pro Zelle bei Offset 10. Die Kachel-IDs 4096, 4160 und 4224 sind festes Eis. Die ursprünglichen Schneekachel-IDs behalten ihre normale Bedeutung. Siehe [tile numbers and editor setup](ts-ice.md#use-the-bundled-ice-in-a-map).

## Kartengröße

`[Map] Size=X,Y,Width,Height`: Breite plus Höhe können bis zu **1024** betragen. Eine Karte, deren Breite plus Höhe mehr als 1024 beträgt oder deren Breite oder Höhe 0 beträgt, wird abgelehnt.

Die Breite plus Höhe bestimmt auch, wie die Overlay-Pakete angeordnet sind:

| Breite + Höhe | Layout | `[OverlayPack]` und `[OverlayDataPack]`, nach der Dekodierung |
| --- | --- | --- |
| bis 512 | Original | 512 × 512 Bytes, Zelle bei `ry * 512 + rx` |
| 513 bis 1024 | Erweitert | 1024 × 1024 Bytes, Zelle bei `ry * 1024 + rx` |

Wählen Sie das Layout ausschließlich anhand der Größe aus, niemals anhand der Position der Überlagerungen. Eine Karte von 300 × 300 verwendet das erweiterte Layout, selbst wenn sich ihr gesamtes Erz unterhalb von Zelle 512 befindet.

Die Kodierung beider Pakete bleibt unverändert (LCW-Blöcke, Base64 über
nummerierte Zeilen). `[OverlayDataPack]` enthält weiterhin ein Byte pro Zelle:
den Frame. `[OverlayPack]` enthält den Overlay-Typ, und `[Basic] NewINIFormat`
bestimmt seine Breite:

| `NewINIFormat` | `[OverlayPack]` | Overlay-Typen |
| --- | --- | --- |
| 4 oder niedriger | ein Byte pro Zelle, 255 für keine | 0 bis 254, dazu 255 für keine |
| 5 oder höher | zwei Bytes pro Zelle, Little-Endian, 65535 für keine | 0 bis 65534, dazu 65535 für keine |

`[OverlayTypes]` in `rulesmd.ini` darf bis zu 65535 Typen registrieren, nummeriert
wie bisher. Eine ID über 254 braucht das Zwei-Byte-Paket, eine solche Karte
schreibt also `NewINIFormat=5`; darunter schreiben Sie wie im Original
`NewINIFormat=4` und das Ein-Byte-Paket. VERA20k entnimmt die Breite allein
`NewINIFormat`, ignoriert die Byte-Anzahl, die manche Werkzeuge zusätzlich
schreiben, und schreibt beim Export nur dann `NewINIFormat=5`, wenn die Karte
wirklich einen Typ über 254 platziert; eine gewöhnliche Karte behält also das
ursprüngliche Paket.

Ältere Karteneditoren und Fremdwerkzeuge lesen das Zwei-Byte-Paket nicht und
können eine Karte mit Typen über 254 nicht speichern; verwenden Sie für solche
Karten einen Editor, der `NewINIFormat=5` kennt.

`[IsoMapPack5]` bleibt unverändert: Jeder Zellendatensatz enthält bereits sein eigenes 16-Bit-`rx` und `ry`. Auch die Objektlisten (`[Structures]`, `[Units]`, `[Infantry]`, `[Aircraft]`) und `[Smudge]` bleiben unverändert, da sie X und Y als separate Zahlen schreiben.

### Zellen mit `rx` von 1000 oder mehr

`[Waypoints]`, `[Terrain]` und `[CellTags]` benennen eine Zelle mit einer Zahl, `ry * 1000 + rx`, wie im Original (`[Terrain]` und `[CellTags]` verwenden Sie `ry * 128 + rx`, wenn `NewINIFormat` unter 4 liegt, was für diese Karten zu klein ist). Eine Zelle, deren `rx` 1000 oder mehr ist, kann nicht auf diese Weise geschrieben werden: Die Zahl wird als eine andere Zelle gelesen. `ry` hat keine solche Grenze. Redakteure sollten dort keine Wegpunkte, Geländeobjekte oder Zelltags zulassen. Dies ist nur bei Karten von Bedeutung, deren Breite plus Höhe etwa 1000 oder mehr beträgt, und nur für Zellen entlang ihrer äußersten Ränder.

## Mehr als acht Spieler

`[Basic] MaxPlayers=` ist ein Schlüssel, den das Originalspiel bereits für seine Kartenliste liest. VERA20k liest es genauso, und ein Wert von 9 bis 120 ergibt auch eine Karte für so viele Spieler. VERA20k verwendet es nur, wenn die Karte einen Startwegpunkt für jeden Spieler hat, nummeriert von 0: für `MaxPlayers=12` Wegpunkte 0 bis 11. Fehlt ein Wegpunkt in diesem Bereich, wird die Einstellung deaktiviert und die Karte wird wie eine normale Karte mit bis zu acht Starts behandelt. Bei Werten unter 9 oder über 120 werden keine Spieler hinzugefügt.

Ohne `MaxPlayers=` zählt VERA20k wie das Original die Wegpunkte 0 bis 7 als Starts.

VERA20ks eigene Zufallskarten schreiben beide Schreibweisen, `MinPlayer`/`MaxPlayer` und `MinPlayers`/`MaxPlayers`, mit den gleichen Zahlen.

### Startwegpunkte sind immer noch Wegpunkte

Ein Start ist ein gewöhnlicher Wegpunkt, der auch markiert, wo ein Spieler beginnt. Trigger, Teamskripte und alles andere, was einen Wegpunkt benötigt, können ihn weiterhin verwenden, da sie die Wegpunkte 0 bis 7 auf jeder Karte verwenden können. Auf einer Karte für 30 Spieler ist Wegpunkt 12 der Startpunkt von Spieler 13 und kann auch der Ort sein, an den ein Auslöser Verstärkung sendet. In Netzwerkräumen finden immer noch höchstens dreißig Spieler Platz; die größeren Zahlen beziehen sich auf Offline-Gefechte.

Was eine Karte nicht kann, ist, einen Wegpunkt unterhalb von `MaxPlayers` irgendwo anders als am Start zu platzieren. Nummerieren Sie auf einer neuen Karte die anderen Punkte ab `MaxPlayers` aufwärts. Die Schlüssel gehen zu 701 und 699 ist die Heimatzelle, es sei denn, `[Basic] HomeCell=` nennt eine andere. Eine ältere Karte, die Wegpunkte 8 und höher für ihre eigenen Punkte verwendet, muss diese Punkte überall dort neu nummerieren, wo sie verwendet werden, bevor sie mehr Spieler aufnehmen kann. Redakteure sollten warnen, wenn ein Auslöser, ein Team oder ein Skript einen Wegpunkt verwendet, den weitere Spieler in einen Start verwandeln würden.

### Häuser für Spieler 9 bis 120

Das Original nennt seine acht Anfangshäuser `<Player @ A>` bis `<Player @ H>` mit den Nummern 4475 bis 4482. VERA20k fährt mit einhundertzwanzig fort: `<Player @ I>` bis `<Player @ Z>`, dann `<Player @ AA>` bis `<Player @ AZ>`, `<Player @ BA>` bis `<Player @ BZ>`, `<Player @ CA>` bis `<Player @ CZ>` und `<Player @ DA>` bis `<Player @ DP>` mit den Nummern 4475 bis 4594. Das `House=` eines Teamtyps erhält den Namen und ein auslösendes Ereignis oder eine Aktion, die ein Haus übernimmt, erhält die Nummer.

### Die Startmarkierungen in der Kartenliste

Die Kartenliste enthält nummerierte Startmarkierungen von `[Header]`: `StartX`, `StartY`, `Width`, `Height`, `NumberStartingPoints` und eine `WaypointN=x,y` Linie für jeden Start, von `Waypoint1`. `NumberStartingPoints` kann bis zu 120 betragen. Eine Kopfzeile, in der eines der fünf Felder fehlt, ein `Width` oder `Height` von 0 oder weniger oder eine Anzahl von 0 oder weniger oder über 120, wird übersprungen und die Karte wird ohne Markierungen aufgelistet.

## Online spielen

Offline-Skirmish bietet Platz für alle 120 Spieler. Ein Netzwerkraum kann dieselbe erstellte Karte mit bis zu 30 Spielern verwenden. Zufallskarten-Seeds mit mehr als 30 Starts werden offline gespielt.

Eine große Karte wird wie jede andere Karte an Spieler gesendet, die sie nicht haben, bis zum 8-MiB-Limit der Lobby für eine Kartendatei ([lobby protocol](lobby-protocol.md)). Jeder in einem Match nutzt die gleiche VERA20k-Version, sodass alle die Karte auf die gleiche Weise lesen.
