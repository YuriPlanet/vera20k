---
layout: default
title: "Tiberian-Sun-Eis"
lang: de
---

# Tiberian-Sun-Eis

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Auf den Schneekarten von Firestorm war Eis zu sehen, das nachgibt. Eine schwere Einheit, die auf Eis fährt, lässt es mit einem Geräusch knacken; ein schwereres Fahrzeug oder eine Einheit auf dem Eis, die bereits Risse aufweist, zerbricht und sinkt, ebenso wie jedes andere dort stehende Fahrzeug. Ein Riss gefriert nach einer Weile und offenes Wasser, auf der Karte als Eis markiert, wächst nach. Yuri's Revenge liest immer noch die Regelschlüssel, hat aber keinen Eiscode. Wählen Sie **Ice Lake** in Skirmish, um das zerbrechliche Eis auszuprobieren. Die beiden Basen stehen sich über eine eingefrorene Abkürzung gegenüber. Grizzlies knacken frisches Eis, Nashörner und Apokalypse-Panzer brechen durch und an beiden Ufern gibt es eine trockene Route um den See.

**Arctic Circle 16 – Ice Passages** ist auch in Skirmish verfügbar. Seine 30 Startpositionen und Straßenbrücken stammen vom *Polarkreis 16*, hochgeladen von LingGuGu in die VERA-Kartenbibliothek. Die Eisvariante fügt jeder der drei zentralen Edelsteininseln eine Nord- und eine Südpassage sowie Kreuzungen an der Nordwest- und Südostflanke hinzu. Beide Karten funktionieren offline mit den Original-YR-Spieldaten. Das Windows-Installationsprogramm fügt das [Arctic map](../../data/Maps/Arctic_Circle_16_Ice_Passages.map) in `VERA20k/Maps` ein. Unter macOS und Linux kopiert das Spiel es beim ersten Start aus der App in den Ordner `Maps` des Profils. Sie können die Datei bearbeiten oder entfernen. Wählen Sie die Karte in Skirmish aus, um mit den Eisübergängen zu spielen. Die Karte aktiviert sie automatisch.

Wählen Sie im Gefecht unter **Choose Map → Commander’s Choice** die Karte **Ice Crossings**.
**Arctic Circle - Ice Crossings** behält die acht Startplätze, Brücken und
Rohstoffvorkommen des Originals. Der See in der Mitte ist zugefroren und
vier Eiswege verbinden die Ufer. Schwere Schiffe können Fahrrinnen brechen.
Wenn diese wieder zufrieren, können Panzer auf dem dünnen Eis einbrechen.

Ist die Originalkarte aus Yuri’s Revenge installiert, legt VERA einmalig
`8_Arctic_Circle_Ice_Crossings.yrm` im Ordner `Maps` Ihres Profils an.
Sie können die Variante bearbeiten oder löschen. Das Original bleibt spielbar.

Wählen Sie auf Karten mit VERA-Eis **Crazy Ivan** aus und greifen Sie mit
gedrückter **Strg**-Taste ein freies Eisfeld an. Sobald die rote Sprengladung
erscheint, bringen Sie Ivan in Sicherheit. Nach der üblichen Zündzeit brechen
im Umkreis von drei Feldern bis zu 29 zusammenhängende Eisfelder auf.
Einheiten auf dem Eis können versinken. Bricht das Eis unter der Ladung
vorher, geht die Ladung verloren.

<a id="use-the-bundled-ice-in-a-map"></a>
## Benutze das gebündelte Eis in einer Karte

Beginnen Sie mit einer Yuri's Revenge-Schneekarte. Legen Sie diese Schlüssel in der Karte selbst fest:

```ini
[Basic]
NewINIFormat=4
IceGrowthEnabled=yes

[Map]
Theater=SNOW
VeraIce=yes

[General]
IceCrackingWeight=2.0
IceBreakingWeight=4.0
```

Diese Kartenoption lädt das Standard-Schneegelände von Yuri's Revenge sowie das Eis von VERA, selbst wenn ein Mod ausgewählt ist. Eine Karte, die die eigenen Schneekacheln eines Mods verwendet, sollte stattdessen dessen Theaterkonfiguration verwenden. Malen Sie Eis dort, wo Fahrzeuge überqueren können sollten. Die vier gebündelten Sets verwenden feste Kachelnummern. Jede Kachel hat eine Zelle bei Unterkachel 0.

| Fliesen | Was malen |
| --- | --- |
| 4096–4159, 4160–4223, 4224–4287 | Drei Eisstile. Die erste Kachel in jedem Satz besteht aus festem Eis. Fügen Sie 16 für die rissige Fliese oder 63 für offenes Wasser hinzu. Die Offsets 1–15 glätten das Eis und 17–62 leiten Wasser neben das Eis. |
| 4288–4335 | Drei Sätze mit 16 Uferplättchen. Beginnen Sie bei 4288, 4304 oder 4320. Addieren Sie 1 für eine Schneebank am Nordrand der Zelle, 2 im Osten, 4 im Süden und 8 im Westen. Shore nutzt die Strandbewegung. Lassen Sie Öffnungen aus festem Eis, durch die Tanks eindringen können. |

Malen Sie beispielsweise die Fliese 4096 über einen See mit einer Breite von mindestens zwei Feldern und lassen Sie eine trockene Route für schwere Fahrzeuge frei. Wählen Sie im World-Altering Editor **Bearbeiten → Eiswachstum umschalten** und bürsten Sie die Zellen, die möglicherweise wieder einfrieren. Verwenden Sie **Clear IceGrowth** auf Dauerwasser. Das letzte Byte jedes `IsoMapPack5`-Zellendatensatzes enthält dieses Flag (1 oder 0). Ein neu erstellter Crack verfügt außerdem über einen eigenen Verfestigungstimer. Die Regeln der Karte können `IceGrowthRate=`, `IceSolidifyFrameTime=` und `Weight=` jedes Fahrzeugs festlegen. Retail YR legt beide Gewichtsschwellen auf 50,0 fest. Ice Lake setzt die Schwellenwerte auf 2 und 4 und gibt `MTNK`, `HTNK` und `APOC` die Gewichtungen 2, 4 und 5. [Ice Lake map](../../src/map/bundled/vera-ice-lake.map)

### Kacheln in einem Editor malen

Das Installationsprogramm liefert `vera_ice.mix` und `vera_ice_tiles.ini` zusammen. Öffnen Sie unter Windows den Ordner `Terrain` neben `vera20k.exe`. Starten Sie unter macOS und Linux das Spiel einmal und öffnen Sie dann `Terrain` neben `VERA.INI` in Ihrem VERA20k-Einstellungsordner. Die Standardeinstellungen sind `~/Library/Application Support/VERA20k/Terrain` unter macOS und `~/.local/share/VERA20k/Terrain` unter Linux. VERA verwaltet diese Freigabedateien. Nehmen Sie alle Änderungen in Ihrem eigenen Editor oder Mod-Ordner vor.

Im World-Altering Editor mit einem Yuri's Revenge-Profil:

1. Verwenden Sie ein separates Editor-Datenverzeichnis mit Zugriff auf Ihre YR-Dateien. Kopieren Sie [vera_ice.mix](../../data/Terrain/vera_ice.mix) aus `FileManagerConfig.ini` des Profils in ein Suchverzeichnis. Fügen Sie unter `[MIXFiles]` `N=vera_ice.mix` hinzu und ersetzen Sie `N` durch die nächste nicht verwendete Nummer.
2. Beginnen Sie mit einer redaktionellen Kopie des Retail- `SNOWMD.INI`. Ersetzen Sie die vier Ice-Einträge im vorhandenen Abschnitt `[General]` durch die Werte in [vera_ice_tiles.ini](../../data/Terrain/vera_ice_tiles.ini). Hängen Sie die fünf Abschnitte `[TileSet0083]` bis `[TileSet0087]` aus derselben Datei an. Für Originalschnee werden die Kacheln 0–963 verwendet. Der erste hinzugefügte Abschnitt reserviert die Lücke bis 4096.
3. Öffnen Sie den Editor erneut und laden Sie eine Schneekarte. Wählen Sie im Kachelbrowser **VERA Ice 1**, **VERA Ice 2**, **VERA Ice 3** oder **VERA Ice Shore** aus. Speichern Sie Ihre Karte mit den Tasten oben. Sie können den Aufbau überprüfen, indem Sie das Beispiel „Ice Lake“ öffnen: Die zentrale Kreuzung sollte Eis an beiden Ufern und offene Tümpel abseits der Mitte zeigen.
4. Legen Sie die fertige Karte in VERAs Ordner `Maps` ab. Teilen Sie einfach die Kartendatei mit anderen Spielern. VERA liefert das Bildmaterial beim Laden der Karte. Das [game files notice](../../LEGAL.md#game-files) deckt das gebündelte Kachelbild ab.

Der Editor nummeriert Kacheln nach ihrer Befehl im Theater und unterstützt benannte MIX-Archive in seiner Dateimanagerkonfiguration (`FileManagerConfig.ini` des World-Altering Editors).

## Benutze das Eistheater eines Mods

Ein Mod kann seine eigenen Schnee-Eis-Grafiken bereitstellen. Die Theater-INI gibt den drei Eis-Sets jeweils 64 Plättchen und dem Eisufer-Set mindestens ein Plättchen. Retail `SNOWMD.INI` benennt alle vier Sets mit null Kacheln. Auf Originalkarten gibt es daher keinen Eis-Timer oder zusätzliche Zufallsziehungen, und die Speicherungen enthalten leere Eisfelder.

```ini
; SNOWMD.INI (the theater), numbered as Tiberian Sun's SNOW.INI
[General]
Ice1Set=31        ; three tilesets of 64 ice tiles each (Ice01, Ice02, Ice03):
Ice2Set=32        ; 0 solid ice, 1-15 smoothed edges, 16 cracked,
Ice3Set=33        ; 17-62 ice/water edges, 63 open water
IceShoreSet=34    ; must hold tiles (Ishore, 48), or ice stays off
ShorePieces=12    ; ice beside these tiles takes an edge piece
WaterSet=21       ; open water, which a break may take in

; RULESMD.INI (or a map), with Tiberian Sun's values
[General]
IceCrackingWeight=2.0   ; a unit at least this Weight= cracks the ice it drives onto
IceBreakingWeight=4.0   ; at least this heavy, it breaks it (retail YR: 50.0 for both)

[AudioVisual]
IceGrowthRate=1.5           ; minutes between growth passes; 0 turns growth off
IceSolidifyFrameTime=1000   ; frames before a crack freezes over
IceCrackSounds=ICECRAK1,ICECRAK2,ICECRAK3   ; one plays at random per crack (not in YR)

; the map
[Basic]
IceGrowthEnabled=yes    ; growth and freezing over (default yes)
```

- Ein Fahrzeug, das mit `Weight=` mindestens `IceBreakingWeight=` auf Eis ankommt, bricht dort das Eis; mindestens einer `IceCrackingWeight=` knackt es und knackt es durch, wenn es bereits geknackt ist. Infanterie und Flugzeuge knacken niemals Eis. Die Eis-TMPs der Tiberian Sun markieren alle ihr Land mit Eis; das Theater verwandelt die Kacheln 17 bis 63 jeder Familie beim Laden in Wasser, sodass nur festes, geglättetes und rissiges Eis Bodeneinheiten transportieren kann.
- Ein Crack nimmt zufällig eines der gecrackten Plättchen der drei Familien, spielt eines von `IceCrackSounds=` in voller Lautstärke ab und friert `IceSolidifyFrameTime=` Frames später wieder ein. Seine ebenfalls rissigen Seiten gefrieren mit.
- Bei einer Pause wird ein 2x2-Block von der Zelle entfernt, indem man an der Oberfläche des Brechers entlang tritt, und zwar nur, wenn alle vier Zellen Eis oder Wasser enthalten. Jedes wird zu gebrochenem Eis (Wasser für jede Einheit), und das Eis um es herum formt sich neu. Infanterie und Flugzeuge auf diesen Zellen werden ohne Tötung entfernt; ihre Triggerereignisse 48 und 29 werden zuerst ausgelöst. Andere Fahrzeuge sinken, mit Ausnahme der Amphibienfahrzeuge (`MovementZone=Amphibious`, `AmphibiousCrusher`, `AmphibiousDestroyer`), die über Wasser bleiben. Die Einheit, die das Eis gebrochen hat, sinkt unabhängig von ihrer Bewegungszone. Eine sinkende Einheit treibt drei Leptonen pro Frame entlang ihrer Front und neun nach unten und ist dann verschwunden, sobald sie sich mehr als 400 Leptonen unter der Erde befindet, was als Verlust ohne Angreifer gewertet wird. Eine `Wake`-Animation markiert jedes einzelne. Eine getötete Einheit sinkt solange, bis sie verschwunden ist.
- Ein `Wall=yes`- oder `Fire=yes`-Sprengkopf zerbricht das Eis, auf das er trifft, oder zerbricht gerissenes Eis, es sei denn, er explodierte an einem Brückendeck über dieser Zelle.
- Alle `IceGrowthRate=` Minuten, mit `IceGrowthEnabled=yes`, gefrieren gebrochenes Eis und offenes Wasser der ersten beiden Familien auf den Zellen, die das IsoMapPack5 der Karte als Eis markiert.
- Die Navigation, das Radar und die Minikarte verfolgen jede Änderung und speichern das Eis. Die Navigationszonen werden am Ende eines Frames, in dem Eis gebrochen ist, einmal neu aufgebaut.

Firestorm-2.0-Beweise: `Read_Theater` `0x4F3950` (die Schlüssel des Sets) und sein Land-Patch `0x4F54A5..0x4F5562` (Rand- und Wasserplättchen sind Wasser); `RandomIceSet` `0x4F89B0`; `Update_Ice` `0x51EB40`, `Smooth_Ice` `0x51EF90`, `Edge_Ice` `0x51FB30` mit seiner Tabelle `0x6D3C04`; `Crack_Ice` `0x520670`, `Break_Ice` `0x520870` mit seiner Footprint-Tabelle `0x8058E0`, `Grow_Ice` `0x520D20`, `Solidify_Ice` `0x520EB0` und `Recalc_Ice` `0x52C580`. Hinzu kommen die `LogicClass::AI`-Schritte `0x506EB7..0x506F6B` und `0x506F84`, `UnitClass::Per_Cell_Process` `0x651890..0x651975`, `Explosion_Damage` `0x4601B4..0x46024F` sowie die `UnitClass::AI`-Senke `0x64DFA3..0x64E122` mit ihrer Drifttabelle `0x80F818`. Der Szenariokonstruktor `0x5DAAF0..0x5DAAFB` trägt den Wachstumstimer. gamemd liest die Regelschlüssel bei ReadGeneral `0x66F192`/`0x66F1B8` und ReadAudioVisual `0x66B523`, `0x66B543` und `0x66B550..0x66B596` und behält `IceGrowthEnabled=` bei Scenario+0x34A8. Code: `sim::world::ice`, `map::resolved_terrain::ice`, `rules::ice_rules` und der Eisarm von `sim::world::sinking`.

Rückstände: Feuersturm lässt auf jeder Schneekarte Eis entstehen, unabhängig davon, welche Sets enthalten sind. VERA braucht echte Fliesen, daher hat ein Theater mit Teilkulissen kein Eis. Firestorm leert die Crack-Sound-Liste, bevor jede Regelebene sie liest; VERA behält die letzte Ebene, die den Schlüssel benennt. Ein Unterbrecher zählt aufgrund seines OnBridge-Status als auf einer Brücke, nicht aufgrund des Firestorm-Höhentests und einer Explosion aufgrund des Brückenkopfes der Zelle, nicht aufgrund ihrer Brückenflagge. Ein Feuersturm reißt Risse und bricht aus jeder Zelle, die eine Einheit erreicht, so dass ein Schiff oder Luftkissenfahrzeug, das schwer genug ist, Wasser unter sich aufbrechen würde; VERA braucht die Einheit auf Eis. In Tiberian Sun und Firestorm erreicht nur die zivile `WINI` (`Weight=4.0`, eine Bodeneinheit) `IceBreakingWeight=`, und jede schwebende oder amphibische Einheit wiegt standardmäßig 1,0 (TechnoType-Konstruktor `0x63ADB2`), sodass sie in keinem Fall Änderungen erreichen. Take_Damage von Firestorm zeigt keine sinkende Flagge an, sodass eine Einheit, die beim Untergang durch Eis getötet wurde, explodiert und verschwunden ist. VERA hält den sinkenden Rumpf von gamemd (`0x00738493`, `0x007364A1`), der explodiert und dann seinen Untergang beendet. Firestorm baut die Zonen bei jeder Pause neu auf (Recalc_Ice); VERA baut sie am Ende des Frames einmal neu auf, sodass die Zonenkonnektivität dem neuen Land innerhalb dieses Frames hinterherhinkt (eine Abweichung im Simulationsmaßstab). Tiberian Sun liefert kein Variantenbild einer Eisplatte, daher trifft der Landfleck, den VERA wie Firestorm auf das Hauptbild anwendet, nie auf eines; die Variante eines Mods behält ihr eigenes Land. `Weight=` behält die Float-Präzision bei, sodass ein Gewicht innerhalb eines Schwellenwerts möglicherweise anders verglichen wird. Ice hakt sich am Matching-Punkt in den eigenen Ankunfts- und Explosionscode von gamemd ein, so dass ein Ankunfts-Gamemd vorzeitig endet (Andocken, Einsteigen in einen Transporter, absorbiert werden) oder eine Explosion, die es früh beendet, nichts knackt. Wie bei Firestorm: Die Pause einer Explosion beansprucht die Trefferzelle viermal, und ein nach Nordwesten ausgerichtetes Schiff treibt eine sinkende Einheit direkt nach unten. Ein Riss, der kaputt gegangen ist, bleibt für immer auf der Einfrierliste; `Edge_Ice` zeichnet offenes Wasser neu, auch wenn es unverändert ist. Wasser gilt als zerbrechlich, und ohne `WaterSet=`-Kacheln zählen 0 bis 12 als Wasser. `Break_Ice` versenkt die Bewohner der Bodenliste einer Zelle (`Cell+0x70`), nicht die auf einem Brückendeck darüber (`Cell+0x74`, `0x454780`). VERAs andere Leser einer sinkenden Einheit behandeln eine durch Eis sinkende Einheit als sinkendes Schiff (keine Zielbestimmung, keinen Befehle).
