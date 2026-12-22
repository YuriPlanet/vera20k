---
layout: default
title: VERA20k-Engine
lang: de
---

# VERA20k

[English](../en/) · [简体中文](../zh-CN/) · **Deutsch** · [العربية](../ar/) · [Русский](../ru/) · [Svenska](../sv/) · [ไทย](../th/) · [Türkçe](../tr/)

[Kampagnenmanifeste](campaign-manifest.md)

Red Alert 2: Yuri's Revenge — in Rust von Grund auf neu entwickelt.

Eine kurze Übersicht über den Code. Wenn sie dem Code widerspricht, hat der Code recht. Der `//!`-Kommentar am Anfang jedes Moduls beschreibt, was es tut und wovon es abhängen darf.

## Der Code

Die Quellpfade unten liegen unter `src/`. Der Workspace hat zwei Crates:

- `vera20k-core` (`src/Cargo.toml`) enthält Assets, Regeln, Karten, Simulation, Netzwerk, gemeinsame Hilfsfunktionen und die Headless- und Skirmish-Einstiegspunkte.
- `vera20k` (`Cargo.toml`) enthält App, Renderer, UI, Audio, Asset-Tools und die Spiel-Exe. Es re-exportiert die Module von core.

- `sim/` — der gesamte Spielzustand und die deterministische Spiellogik.
- `render/` — der Renderer auf Basis von wgpu.
- `app/` — Fenster, Eingabe, Laden und Speichern; verbindet sim, render, ui, audio und net.
- `ui/` — Menüs, Dialoge, Bildschirme im Spiel und die Seitenleiste.
- `audio/` — Soundeffekte und Musik.
- `net/` — deterministischer Lockstep. Einen Netzwerktransport gibt es noch nicht.
- `rules/` — die INI-Dateien des Originalspiels und ihre Ebenen.
- `map/` — Karten, Umgebungen (Theater), Gelände, Trigger und der Zufallskartengenerator.
- `assets/` — Parser für die Dateiformate des Originals (`.mix`, `.shp`, `.vxl`, `.pal`, Bink-Videos und mehr).
- `util/`, `asset_tools/` und `bin/` — gemeinsame Hilfsfunktionen, Asset-Inspektion und zusätzliche Programme.

## Wie alles zusammenpasst

Der gesamte veränderliche Spielzustand liegt in einer einzigen Struktur, `Simulation` (`src/sim/world/mod.rs`). `SimRuntime::advance_frame()` führt einen Frame in der Reihenfolge des Originalspiels aus.

Die App setzt Spielereingaben in Befehle für die Simulation um. Nach jedem Frame übergibt sie den neuen Zustand an den Renderer und spielt die Sounds ab, die der Frame erzeugt hat. Das Rendering liest den Simulationszustand nur, und `sim/` hängt nie von `render/`, `ui/`, `audio/` oder `net/` ab.

![Die Anwendung sendet Befehle an die Simulation, die den Weltzustand zurückgibt; die Anwendung sendet Zeichendaten an das Rendering.](../images/architecture.de.png)

## Determinismus

Gleicher Zustand, gleiche Eingaben und gleicher Zufalls-Seed müssen auf jeder Plattform und jeder CPU dasselbe Ergebnis liefern.

- Die Simulationsmathematik bevorzugt den Festkommatyp `SimFixed` gegenüber Gleitkommazahlen.
- Drei Zufallszahlenströme entsprechen den drei Generatoren des Originals. Eine Ziehung aus dem falschen Strom verändert jede spätere Ziehung.
- Objekte kommen in der Reihenfolge der aktiven Objekte des Originals an die Reihe.

Im normalen Spiel wird der gesamte Zustand alle 15 Frames für das Diagnose-Replay-Log gehasht; Tests und Benchmarks können jeden Frame hashen. Der Mehrspielermodus hat eine eigene Synchronisations-Prüfsumme pro Frame; Berechnung, Austausch und Vergleich übernehmen die Zuständigen für Simulation, Sitzung und Netzwerkbefehl.
## Funktionsübersicht

- [Wiedergabe als Video](../en/replay-video.md): eine aufgezeichnete Partie mit dem echten Renderer und ffmpeg als MP4 rendern.
- [Kampagnenserien](campaign-manifest.md) beschreibt Etappen, Rollen, Übertragung, lokale Prüfung und Raumeinrichtung.
- [Automatische Reparatur](auto-repair.md): In den Optionen aktivieren, dann reparieren sich beschädigte Gebäude selbst.
- [Kampagnengeschwindigkeit](../en/campaign-game-speed.md): Die Spielsteuerung zeigt in jeder Kampagnenmission die Spielgeschwindigkeit, und Neustart und die nächste Mission behalten die gespielte Geschwindigkeit.
- [Automatisches Speichern](../en/autosave.md): `[VERA] AutosaveMinutes=` speichert eine Offline-Partie alle paar Minuten.
- [Speicherkompression](../en/save-compression.md): `[VERA] SaveCompression=` komprimiert neue Spielstände, während die Ladenseite deren Kopf noch liest.
- [Film-Untertitel](../en/movie-subtitles.md): der behobene CJK-Glyphenbeschnitt, die Option `[VERA] MovieSubtitleOutline=` und der Offline-Renderer `subtitle-preview`.
- [Farbsehfilter](color-vision-config.md): die Option `[VERA] ColorVisionMode=` für Daltonisierung des gesamten Viewports.
- [Breitbild-Grafiken](../en/widescreen.md): eigene Bilder eines Mods oder Spielers für die Menüs `[VERA] WideMainMenu=`, Punktetabellen und Ladebildschirme.
- [HD-Grafik](../en/hd-art.md): der Schalter `[VERA] HdArt=`, KI-hochskalierte Grafik über dem mausradgezoomten Schlachtfeld und eine HD-Seitenleiste (Bild auf/ab schaltet sie um).
- [Opus-Klänge und -Musik](../en/opus-audio.md): eine Datei `<name>.opus` wird anstelle eines Klangs, eines Musikstücks oder eines Spotts abgespielt.
- [Endspielbildschirme](ini-end-game-screens.md): Urteilskarte, ihr Thema und die eigene Grafik der Punktetabelle.
- [Fährenbefehl](ferry.md): J drücken und ein Ziel anklicken; ein Transport bringt Einheiten dorthin und kommt für mehr zurück.
- [Formationslinie](formation-line.md): F halten und mit der linken Taste ziehen, um eine Gruppe entlang einer gezeichneten Linie auszurichten.
- [Gesundheitsstreifen-Modi](health-bars.md): die Client-Option `[VERA] HealthBars=`.
- [RA2-Modus](ra2-mode.md): in den Optionen aktivieren; der nächste Start spielt das Original-Red-Alert-2.
- [Spielfehler des Originals beheben](original-bug-fixes.md): das Kästchen in den Spieloptionen, das Fehler des Originalspiels behebt, mit einer Zeile je Korrektur.
- [Lobby-Spielerfarben](skirmish-colors.md): die dreißig Farben der Lobby und `[SkirmishColors]` für eigene.
- [Schnittstellenlayout](interface-layout.md): `veraui.ini`, eigene Plätze für Seitenleiste, Kommandoleiste und deren Teile.
- [VERA-KI](vera-ai.md): der stärkere Computergegner, den Scharmützel und Onlinematches spielen, und das Optionskästchen, das die KI des Originalspiels zurückbringt.
- [Computerspieler wählen den nächsten Feind](ai-nearest-enemy.md): `[General] AINearestEnemy=` verhindert, dass im Jeder-gegen-jeden der Mensch als Feind gewählt wird.
- [Sprungjets landen neben einer besetzten Zelle](jumpjet-land-nearby.md): `[JumpjetControls] LandNearby=` schickt einen abgewiesenen Nighthawk auf die nächste freie Zelle.
- [Weiche Jumpjet-Ausrichtung](jumpjet-smooth-facing.md): `[JumpjetControls] SmoothFacing=` verhindert das Rucken des Rumpfs beim Start und Entladen.
- [Hochbrückendecks](level-bridge-decks.md): eine Hochbrücke behält eine Deckhöhe und kann so über ein Tal oder einen Hang führen.
- [Minikarten-Beacons](minimap-beacons.md): in den Optionen aktivieren, B drücken und die Minikarte anklicken.
- [Menüreferenz](menu-reference.md): jede Seite und jedes Menü, mit dem Ort, an dem die Einstellung gespeichert wird.
- [Kartenformat](map-format.md): größere Karten und Karten für bis zu 30 Spieler, für Karten- und Werkzeugautoren.
- [Primärfabrik-Rotation](primary-rotation.md): mehrere Fabriken wählen und I drücken, damit sie abwechselnd primär sind.
- [Zufällige Karten-Extras](random-map-extras.md): Share-Codes, Voreinstellungen und Auswahlen für erzeugte Karten sowie `RMGMD.INI [Extras]` für Mods.
- [Externe Starts](spawn.md): `vera20k --probe` und `--generate-map`, die ein Launcher vor einem `-SPAWN`-Spiel ausführt, sowie `probe()` und `generate_map()` im Browser.
- [Beziehungsfarben](relation-colours.md): Alt+A zeichnet die eigene Seite blau, Verbündete grün und Feinde rot.
- [SHP-Geschütztürme](ini-shp-turret-anims.md): die Regeln für einen Gebäudeturm als 32-Frame-Animation.
- [Spalten der Build-Liste](sidebar-columns.md): die Optionsliste, die drei bis fünf Baubilder pro Reihe in die Breite der Seitenleiste legt.
- [Scharmützel-Cheats](skirmish-cheats.md): Credits geben, die Karte aufdecken und Fahrzeuge in einem Offline-Spiel erzeugen.
- [Geländeverformung](terrain-deformation.md): die Spieloptionen im Scharmützel, die Explosionen Dellen und Nukes Krater hinterlassen lassen.
- [Superwaffenlimit](superweapon-limit.md): der Schieberegler für bis zu 20 jeder Superwaffe, jede lädt ihren eigenen Schuss, und `SuperWeaponPerBuilding=`.
- [Kein automatischer Angriff auf Erntefahrzeuge](../en/no-harvester-auto-attack.md): das Kästchen in den Spieloptionen, das Einheiten davon abhält, Erntefahrzeuge selbst als Ziel zu wählen; Erntefahrzeuge nehmen weiterhin Schaden.
- [Tiberian-Sun-Eis](ts-ice.md): Ice Lake, die mitgelieferten Eisfliesen für Schneekarten und Firestorms Eismechanik.
- [Regeln, die Retail ungenutzt lässt](dormant-stock-rules.md): `Assaulter=`, `CanDetonateTimeBomb=` und andere gamemd-Schlüssel, die nur ein Mod oder eine Karte einschaltet.
- [Tiberian-Sun-Ionenkanone](ts-ion-cannon.md): `Type=IonCannon`, die Superwaffe, die einen Ionenstrahl auf eine Zelle feuert und von Mod oder Karte per Eintrag aktiviert wird.
- [Mehrere Gewitterstürme gleichzeitig](../en/lightning-storm-concurrency.md): `[General] LightningStormMaxConcurrent=` lässt einen Mod oder eine Karte mehrere Stürme zugleich laufen; ohne den Schlüssel spielt das Retail-Spiel mit einem Sturm weiter.
- [Tiberian-Sun-Limpets](ts-limpets.md): `LimpetFactor=`, `AV=`, `IsLimpetMine=` und `IsLimpetDrone=`, Firestorms Limpet-Minen, die ein Fahrzeug verlangsamen.
- [Tiberian-Sun-Trümmergeräusche](ts-anim-sounds.md): die von Yuri’s Revenge verworfenen `BounceSound=`- und `ExpireSound=`-Schlüssel für springende Trümmer und `[VoxelAnims]`.
- [Tiberian-Sun-Netze](ts-webs.md): Firestorms `Webby=`-Sprengköpfe, die Infanterie festhalten, mit `IsWebImmune=` und der `Struggle`-Sequenz.

