---
layout: default
title: "Endspielbildschirme"
lang: de
---

# Endspielbildschirme <a id="end-game-screens"></a>

[English](../ini-end-game-screens.md) · [简体中文](../zh-CN/ini-end-game-screens.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


`[EndGameScreens]` lässt einen Regelsatz festlegen, wie ein Spiel aussieht, wenn es endet. Es gibt zwei Orte, an denen ein Match endet, und sie hatten früher ein gemeinsames Bild und ein gemeinsames Thema. Sie sind jetzt separate Hälften mit separaten Schlüsseln:

* **das Urteil** – die Karte, die sich über dem Schlachtfeld erhebt, auf dem das Spiel entschieden wurde, in dem Platz, den das Einzelhandelsbanner `GRFXTXT` einnimmt (`Tactical 6D4B25 -> 6D4E20`), mit dem Thema, das damit beginnt;
* **die Partiturseite** – der Hintergrund und das Thema des Dialogs `0x108`.

Dies ist eine Produkterweiterung: gamemd liest überhaupt kein `[EndGameScreens]`. Die einzigen nativen Pfade, die es speist, sind diejenigen, auf die es projiziert – der Banner-Slot oben und der eigene Hintergrund des Partiturdialogs (`0x0072D730`) und das Themenliteral (`0x0082FEBC` `SCORE`).

## Registrierung <a id="registry"></a>

```ini
[EndGameScreens]
0=AlliedEnd
1=SovietEnd
```

`N=Section` registriert `[Section]` als Eintrag. Der zutreffende Eintrag ist der erste in der Registrierungsreihenfolge, der das Land des **lokalen Spielers** nennt und etwas über das Ergebnis aussagt – schreiben Sie also zuerst enge Einträge und zuletzt einen Sammeleintrag. Ein Abschnitt ohne `Country=` deckt jedes Land ab; `*` oder `All` bedeutet dasselbe. Ländernamen sind die Schlüssel von `[Countries]`, Groß- und Kleinschreibung wird nicht beachtet.

## Ein Eintrag <a id="one-entry"></a>

```ini
[AlliedEnd]
Country=Americans,British,French,Germans,Alliance

; the verdict: the RA3 Allied card, whole and unclipped
VictoryArt=ENDAWIN.SHP
VictoryPalette=ENDAWIN.PAL
VictoryMusic=Power
DefeatArt=ENDALOS.SHP
DefeatPalette=ENDALOS.PAL
DefeatMusic=InDeep

; the score page: Allied artwork behind the score columns
ScoreVictoryArt=SCAWIN.SHP
ScoreVictoryPalette=SCAWIN.PAL
ScoreVictoryMusic=SCORE
ScoreDefeatArt=SCALOS.SHP
ScoreDefeatPalette=SCALOS.PAL
ScoreDefeatMusic=SCORE
```

| Schlüssel | Bedeutung |
|---|---|
| `VictoryArt=` / `DefeatArt=` | SHP, dessen **erster Frame** die Karte ist. Muss installiert sein; Eines, das das Spiel nicht öffnen kann, wird protokolliert und das Verkaufsbild bleibt erhalten. |
| `VictoryPalette=` / `DefeatPalette=` | Optional, eine pro Artikel. Weggelassen: die Palette der Seite, die ein in den eigenen Farben der Seite gezeichnetes Bild haben soll. |
| `VictoryMusic=` / `DefeatMusic=` | Ein **Themenname** von `[Themes]` in `theme.ini` / `thememd.ini`, niemals ein Dateiname. Die eigenen Tonarten der Partiturseite sind `ScoreVictoryMusic=` / `ScoreDefeatMusic=`. |

Jede Hälfte kann einzeln geschrieben werden. Wenn man nur die Hälfte der Partitur schreibt, verlässt man das Schlachtfeld. Wenn man nur die Hälfte des Urteils schreibt, verbleibt die Partiturseite bei ihrem Nebenthema.

**Musik ist ein Thema, kein Track.** Der Name muss in `[Themes]` (`theme.ini` für das Set von RA2, `thememd.ini` für Yuri's Revenge oder [declared theme catalog](ini-roots.md) des Mods deklariert werden, und `Sound=` dieses Eintrags benennt das Audio. Retails eigenes End-of-Match-Thema ist `SCORE`; Die In-Match-Playlist-Themen (`Power`, `InDeep`, `Motorized`, ... – die vollständige Liste finden Sie in `[Themes]`) funktionieren ebenfalls und sind das, was ein bestimmtes Urteilsthema normalerweise will.

## Bilder <a id="pictures"></a>

| Halb | Steckplatz | Größe |
|---|---|---|
| Urteilskarte | das taktische Sichtfenster, zentriert; die Seitenleiste und das Radar bleiben unbedeckt | erstellt für `GRFXTXT`'s 354x512, ganz gezeichnet – nie beschnitten |
| Score-Hintergrund | der gesamte Partiturdialog im Format 800x600, hinter den Spalten | füllt den Dialog; auf 4:3 zugeschnitten |

`tools/end_game_cards.py` wandelt die Endspielgrafik von RA3 in beide Hälften um:

```sh
python -m tools.end_game_cards --sources <ra3-art-dir> --out <game-dir>
```

Banner werden ohne Ausschnitt im Format 354 x 512 ausgegeben (die RA3-Karten sind Banner, keine Punkteseiten – die frühere Verwechslung, die 2:1-Bildern einen 4:3-Slot gab); Partiturseiten werden aus den Hintergrundbildern ausgeschnitten, um den Dialog zu füllen.

## Der Beat, in Ordnung <a id="the-beat-in-order"></a>

Mit `Custom End Game Movie` **on** und einem geschlagenen Computerkommandanten, der einen Verlustclip hat:

1. Der letzte Gegner fällt: Die Karte des Urteilsspruchs wird im Bannerschlitz angezeigt – das Bild des Landes, wenn die Regeln einen Namen festlegen, andernfalls das Bild des Einzelhandels – und der Clip beginnt im Radarfenster. Die beiden teilen sich den Bildschirm: Die Karte ist in der taktischen Ansicht zentriert, der Clip wird im Radarfenster daneben abgespielt;
2. Das Schlachtfeld läuft für den Einzelhandel `SavourDelay` weiter, dann wird das Ergebnis veröffentlicht und das Schlachtfeld stoppt, im selben Frame wie beim Ausschalten, in einer Wiedergabe oder in einem Headless-Lauf. Die eigene Zeile des Ergebnisses („Sie haben gewonnen“ oder „Sie haben verloren“) wird angesagt, sobald kein Clip im Weg ist;
3. Das Thema des Urteils beginnt mit dem Ergebnis, und der Rest des Clips wird über dem gestoppten Schlachtfeld und unter der Karte abgespielt.
4. Der Clip endet: Der Teardown wird ausgeblendet und die Partiturseite übernimmt. Der Takt der Karte wird ab dem Frame gezählt, in dem die Karte erschien, sodass ein Clip, der bereits darunter abgespielt wurde, keine zusätzliche Wartezeit verursacht. Bei einem Urteil ohne Clip bleiben die vollen drei Sekunden erhalten.

Wenn der Schalter **aus** ist, gibt es keinen Clip und keine Wartezeit: Die Karte wird nach der Veröffentlichung des Ergebnisses hochgefahren, drei Sekunden lang gehalten und der Einzelhandels-Teardown erscheint auf dem Bildschirm.

**Früh verlassen.** Während der Clip abgespielt wird, wird das In-Game-Menü weiterhin geöffnet (die Menüschaltfläche in der Seitenleiste oder Esc). „Mission abbrechen“ schneidet dort den Clip ab und geht direkt zur gleichen Partiturseite: Das Ergebnis wurde veröffentlicht und die Partitur gespeichert, bevor der Clip begann, sodass sich keine der Zahlen ändert.

**Ein Spiel abbrechen.** Die Abbruchmission während eines Gefechts endet auf der Punkteseite, anstatt zur Shell zurückzukehren, mit den Zählern, die das Spiel verdient hatte, als der Spieler das Spiel verlassen hat. Diese Zeilen sind die Rohstatistiken: Ein abgebrochenes Spiel hat keinen Endvorteil, daher wird der Siegbonus des Überlebenden nicht dafür gezogen (und der Szenario-RNG bleibt unberührt). Die Seite übernimmt die lose Hälfte des Nebenthemas und von `[EndGameScreens]`. Eine Karte mit `SkipScore`-Set, eine Kampagnenmission, ein LAN/WOL-Match und eine Koop-Runde behalten ihre eigenen Ausgänge.

Der Punktestand zählt nach dem Ergebnis nichts mehr: Kills, Verluste und die verstrichene Zeit hören auf dem Frame auf, in dem er veröffentlicht wird.

## Schalter <a id="switches"></a>

Drei Umschalter in den Optionen, gespeichert als `[VERA]`-Tasten in `VERA.INI`, standardmäßig alle aktiviert:

| Option | `[VERA]` Schlüssel | Was es steuert |
|---|---|---|
| Benutzerdefiniertes Endspiel-Banner | `CustomEndGameBanner=` | die Karte und ihr Thema |
| Benutzerdefinierter Endspielstand | `CustomEndGameScore=` | Hintergrund und Thema der Partiturseite |
| Benutzerdefinierter Endspielfilm | `CustomEndGameMovie=` | ob die Karte und die Punkteseite auf den Clip des unterlegenen Kommandanten warten |

Keiner von ihnen ändert die Simulation: Das Ergebnis wird im selben Frame veröffentlicht, egal was sie sagen.

## Welche Modi bekommen was? <a id="which-modes-get-what"></a>

| | Urteilskarte | Partiturseitenkunst | Urteilsthema | Clip des verlorenen Kommandanten |
|---|---|---|---|---|
| Scharmützel | ja | ja | ja | ja, und der Teardown wartet darauf |
| LAN / WOL | ja | ja | ja | Nein, aber die 3 s der Karte setzen den Punktedialog immer noch 3 s später als Retail |
| Kampagne | nein | nein | nein | nein – Missionen verwenden ihre eigenen Ergebnisdialoge |
| Wiedergabe wiederholen | nein | nein | nein | nein – der aufgezeichnete Stream besitzt das Timing |
| Beobachter | keine eigene Karte | Einzelhandelsseite | Einzelhandelsthema | nein |
| Verlassenes Gefecht | no (der eigene Ausgang des Spiels) | ja | die Hälfte verlieren | nein – die Partiturseite ist sofort verfügbar |
