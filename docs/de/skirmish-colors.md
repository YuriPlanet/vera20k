---
layout: default
title: "Farben der Lobby-Spieler"
lang: de
---

# Farben der Lobby-Spieler

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Yuri's Revenge listet acht Spielerfarben auf. VERA20k bietet Platz für bis zu dreißig Spieler, der Scharmützel-Bildschirm, die LAN- und Online-Spielräume und die Liste „Meine Informationen“ enthalten also dreißig: zuerst dieselben acht, dann zweiundzwanzig weitere. Keiner ist schwarz, weiß oder grau.

Dies ist eine VERA20k-Funktion. gamemd hat keine solche Liste, daher hat nur die von ihm erweiterte Konvertierung eine native Adresse (`Game_GetLinkedColor`, `0x0069A310`).

## Was bleibt wie im Original

- Im Original bleiben die acht Farben und ihre Reihenfolge auf den Plätzen 0 bis 7 erhalten.
- Die Farbnummer eines Beobachters (8).
- Eine zufällige Farbe. Während eine der acht Farben kostenlos ist, zieht Random genau wie gamemd aus den acht Farben, sodass ein Spiel mit acht oder weniger Spielern gleich aussieht, es sei denn, jemand wählt eine der neuen Farben von Hand aus. Bei mehr als acht Spielern nimmt Random dann die neuen Farben, die niemand besitzt, und verwendet eine Farbe nur dann wieder, wenn alle aufgelisteten Farben verwendet werden.

## Spielerfarben einer Mod

In `uimd.ini` verbindet der Abschnitt `[Colors]` ein Farbfeld der Lobby mit der Farbe der Einheiten. Bei `Slot1.ColorScheme=Teal` sucht VERA in den Regeln nach dem Namen `Teal`. `Slot1.DisplayColor=0,128,128` legt das Farbfeld in RGB fest. Fehlt ein gültiger RGB-Wert, verwendet VERA die Farbe des Schemas.

Ab Platz 1 sind mindestens acht verschiedene Farbschemata in Folge nötig. `Count` begrenzt die Anzahl der gelesenen Plätze. VERA füllt die übrigen Plätze aus der Farbliste der Lobby auf und überspringt doppelte Einträge. Nummer 8 bleibt für Zuschauer reserviert, die neunte Spielerfarbe trägt daher die Nummer 9. Ist Ares ausgeschaltet, gilt die normale Liste.

Enthält eine vom Client exportierte Offline-Datei `spawn.ini` sowohl `UIGameMode`
als auch `UIMapName`, prüft VERA die `GameOptions.ini` des aktiven Client-Themes
im Startverzeichnis. Enthält die vierte Spalte von `[MPColors]` lückenlos 9 bis
30 Farbnummern ab 0, überspringt VERA beim Import für Spieler und Computer ab
Nummer 8 den Zuschauerplatz. Die Client-Farbe 8 entspricht damit `Slot9`.
Normale VERA-Startdateien und Netzwerkspiele behalten ihre Nummerierung.

Offline ist für `SpecialHouseIsAlly` der Standardwert `Yes` auch ohne Angabe
zulässig. Im Netzwerk bleibt die ausdrückliche Angabe `No` erforderlich.

## Die Liste

Die Farben nach der Acht sind eine Liste in der Regel-INI, in der Reihenfolge, in der sie in der Lobby angezeigt werden:

```ini
[SkirmishColors]
1=VeraBurgundy
2=VeraRose
3=MyTeal

[Colors]
MyTeal=123,255,145
```

- Jede Zeile benennt einen `[Colors]`-Eintrag. `[Colors]` Werte sind Farbton, Sättigung, Wert, jeweils 0 bis 255, wie für jede andere Farbe im Spiel.
- Die Liste enthält maximal 22 Namen. Spätere werden ignoriert.
- Ein Name, den `[Colors]` nicht hat, wird übersprungen, es sei denn, es handelt sich um einen eigenen Namen von VERA20k (unten).
- `none` wird übersprungen, sodass `1=none` allein die Lobby mit den ursprünglichen acht verlässt.
- Eine doppelt aufgeführte Farbe oder einer der acht eigenen `[Colors]`-Einträge wird einmal aufgeführt.
- Ohne einen Abschnitt `[SkirmishColors]` verwendet die Lobby die Liste von VERA20k.
- Regeln, deren `[Colors]` weniger als die 15 Einträge hat, die die ursprünglichen acht benötigen, erhalten keine der eigenen Farben von VERA20k; Namen, deren `[Colors]`-Definitionen funktionieren immer noch.

Fügen Sie den Abschnitt in `rulesmd.ini` eines Mods ein. In einem Netzwerkspiel benötigt jeder Spieler die gleiche Liste, und die Setup-Bildschirme eines Raums lesen sie aus den eigenen Regeln jedes Spielers.

## VERA20ks eigene Farben

Dies sind die Standardlisten in der Reihenfolge. Ihre Werte leben in [`src/rules/skirmish_colors.ini`](../../src/rules/skirmish_colors.ini).

| Name | H,S,V | Name | H,S,V |
| --- | --- | --- | --- |
| `VeraBurgundy` | 250.255.120 | `VeraMint` | 107.120.255 |
| `VeraRose` | 249.135.252 | `VeraSeaGreen` | 113.210.200 |
| `VeraHotPink` | 227.255.255 | `VeraTeal` | 123.255.145 |
| `VeraPlum` | 229.255.170 | `VeraAzure` | 138.255.215 |
| `VeraBrown` | 23.255.144 | `VeraRoyalBlue` | 168.255.215 |
| `VeraTan` | 18.150.195 | `VeraNavy` | 165.210.125 |
| `VeraBronze` | 41.240.190 | `VeraSteelBlue` | 139.240.125 |
| `VeraLime` | 54.255.235 | `VeraPeriwinkle` | 166.120.255 |
| `VeraOlive` | 49.159.140 | `VeraViolet` | 188.255.255 |
| `VeraNeonGreen` | 84.255.255 | `VeraLavender` | 185.120.175 |
| `VeraForest` | 86.251.120 | `VeraOrchid` | 204.165.255 |

Um einen zu ändern, definieren Sie denselben Namen in Ihrem `[Colors]`:

```ini
[Colors]
VeraTeal=120,255,200
```

Ein aufgelisteter Name, den die Regeln `[Colors]` weglassen, wird nach den eigenen Einträgen der Regeln hinzugefügt, sodass die ursprünglichen Einträge ihren Platz behalten. Eine Karte kann diese Namen auch im `Color=` eines Hauses verwenden.

## Wie eine Farbe nummeriert wird

Die Farbe eines Spielers ist eine Zahl in gespeicherten Einstellungen, Wiedergabeen und Netzwerkspielen: 0 bis 7 für die ursprünglichen acht, 8 für einen Beobachter und 9 bis 30 für die obige Liste in der Reihenfolge. gamemd übergibt eine Zahl von 9 aufwärts als Farbschemaindex; VERA20k liest stattdessen 9 bis 30 als Liste und belässt jede höhere Zahl so, wie es gamemd angegeben hat.

## Teamfarben

Die Teamfarben von Quick Team Setup geben jedem Team in Scharmützeln mit zwei oder mehr Teams und in einem LAN- oder Online-Spielraum mit eingestellten Teams seinen eigenen Bereich auf der Liste. Die Farben werden nach ihrem `[Colors]` Farbton sortiert und der Kreis wird in einen Bereich pro Team eingeteilt, jeweils die gleiche Anzahl an Farben, wobei das erste Team auf Rot zentriert ist, sodass zwei Teams warm gegen kühl spielen. Die Spieler jedes Teams erhalten Farben, die über das gesamte Spektrum verteilt sind. Während jedes Team in seinen Bereich der ursprünglichen acht passt, werden nur die acht verwendet. Jeder Spieler erhält immer noch eine andere Farbe, solange die Liste reicht, und jeder kann seine Farbe nachträglich ändern.

Ein Spielraum schreibt den Namen jedes Teams in die Farbe seiner Spieler: die Farbfamilie, die die meisten von ihnen teilen, oder, wenn keines die Mehrheit hat (wie nach Teamfarben), die Mischung aller ihrer Farben. Ein Team ohne gewählte Farbe behält die reine Textfarbe.

## Ältere Versionen und Online-Spiel

- Es wird nichts Neues gesendet: Ein Raum trägt bereits jede Farbe als Zahl von 0 bis 255 und der Lobby-Server gibt sie unverändert weiter.
- Ein Spiel von vor dieser Liste kann nicht mit einem übereinstimmen, das es hat: LAN- und Online-Spiele verweigern bereits vor dem Start einen anderen Build.
- Die Rückkehr zu einer älteren Version ist sicher. Ihre eigene Farbe wird als `[MultiPlayer] Color=` und `ColorEx=` gespeichert. Eine neue Farbe wird als `Color=0` mit ihrer Nummer in `ColorEx=` gespeichert, die in einem älteren Spiel als erste ausgewählte Farbe gelesen wird. Beim nächsten Speichern wird die neue Farbe vergessen. Die neuen Farben der Computerspieler kommen dort als Zufall zurück.

## Wo VERA20K es besitzt

- `rules/skirmish_colors.rs`: die Liste, die eingebauten Farben und die Konvertierung von einer Farbnummer in ihren `[Colors]` Eintrag (`SkirmishColorMode`).
- `skirmish_launch.rs`: die zufällige Farbauslosung (`draw_collision_free_color`).
- `ui/skirmish_shell/state/combos.rs`: Die Liste, die jedes Farbfeld zeigt (`available_color_choices`).
- `app/frontend/skirmish_shell_render/controls.rs`: die Farbfelder (`house_color_tint`) und die Farbe eines Teamnamens (`team_caption_tint`).
- `ui/team_tools.rs`: Bereiche der Teamfarben (`colors_by_team`), die von Gefechts- und Spielräumen verwendet werden.
- `app/frontend/spawn_ini.rs`: die Farben, die ein `spawn.ini` benennen kann (`color`), und `app/spawn_probe.rs` die Liste, die `--probe` meldet (`color_names`).

## Reste

- Die neuen Farben haben in der Statuszeile unter der Lobby keinen Namen; die acht Keep Gamemds (`STT:PlayerColor*`).
- Quick Match spielt im Original Acht. Eine gespeicherte neue Farbe wird dort als „Zufällig“ angezeigt.
- Ein Spiel, das von einem `spawn.ini` aus gestartet wird, nimmt die Farben 0 bis 7 und 9 bis 30 an, wie es bei einem Raum der Fall ist; 8 gehört dem Beobachter und wird abgelehnt. `--probe` listet die zusätzlichen Farben auf, die die Regeln enthalten. Ein Launcher sollte 9 bis 30 nur an diese Version oder höher senden: Ein älteres Spiel lehnt das `spawn.ini` ab.
- Eine `spawn.ini` Farbe von 9 bis 30, die die Regelliste nicht enthält (die eigene kürzere `[SkirmishColors]` eines Mods), wird nicht abgelehnt: Sie durchläuft die GameMD-Konvertierung und kann wie eine der acht aussehen, die ein anderer Spieler hat. Die Retail-Regeln listen alle 22 auf.
- Der Ladebildschirm wählt die Farbe jedes Spielers aus, wobei die Regeln vor der Karte geladen werden. Eine Map- oder Modus-INI, die ihre eigenen `[Colors]`-Einträge hinzufügt, kann dort eine neue Farbe als eine andere anzeigen lassen; im Match stimmt es.
- Ein Host wandelt eine von einem geänderten Spiel gesendete Farbnummer, die in seiner Lobby nicht aufgeführt ist, noch nicht in „Zufällig“ um. Es wird wie vor dieser Liste in Grau oder einer anderen Hausfarbe gezeichnet.
- Eine Karte, deren eigene Regeln sich ändern `[SkirmishColors]` ändert, was eine ausgewählte Farbe in diesem Spiel ist; in der Lobby wird die Liste der vor der Karte geladenen Regeln angezeigt.
