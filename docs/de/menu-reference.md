---
layout: default
title: "Menüreferenz"
lang: de
---

# Menüreferenz

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jede Seite und jedes Menü, die ein Spieler während oder außerhalb eines Spiels öffnen kann, muss aus dem Quellcode gelesen werden. Wenn der Code nicht mit dieser Seite übereinstimmt, ist der Code richtig; Korrigieren Sie diese Seite mit der gleichen Änderung.

**Anmerkungen**

- Retail-Etiketten (Tasten, die mit `GUI:`, `STT:`, `TXT_` beginnen) stammen vom `ra2md.csf` des Spielers. VERAs eigene Etiketten stammen von `src/i18n/vera20k.en.ini`.
- 【】 gibt an, wo ein Wert gespeichert wird. Ein `[Section] Key` ohne Dateinamen befindet sich in VERA.INI.
- „Nur dieser Lauf“ bedeutet, dass der Wert im Speicher verbleibt und beim Neustart des Spiels zurückgesetzt wird.

## 1. Außerhalb eines Spiels

```
Launch
├─ EA logo / intro movie (only Esc skips them; the intro plays on the first launch only)
├─ Startup splash (at least 6 s, no controls)
├─ Startup failure card (game files not found / menu failed to load / config.toml unreadable / settings folder unusable)
│   ├─ Quit
│   └─ Import Game Files (Android only) → Choose Folder / Cancel / Close
├─ Update offer (desktop only, appears once the main menu is idle): Update or Download / Skip Version【[VERA] SkipUpdate】/ Later
│
└─ Main Menu
    ├─ Single Player
    │   ├─ New Campaign → campaign selection: Allied / Soviet emblem (click to start), Difficulty slider (Easy/Normal/Hard)【[Options] Difficulty】, Back
    │   ├─ Load Saved Game (greyed with no saves): save list (double-click loads), Load, Back
    │   ├─ Skirmish setup
    │   │   ├─ Player name【[MultiPlayer] Handle】
    │   │   ├─ Each row (8 shown, up to 120 slots): Side, Color, Start, Team; computer rows add AI (None/Easy/Normal/Hard)
    │   │   ├─ Sliders: Game Speed (incl. 90 ticks/s and Unlimited), Credits (5000–10000, plus 30000 and 100000), Unit Count
    │   │   ├─ Checkboxes: Short Game, MCV Repacks, Crates Appear, Super Weapons, Build Off Ally
    │   │   │     【all of the above in [Skirmish]; the rows in SkirmishSetups.ini】
    │   │   ├─ Quick Team Setup list: Team Starts, Team Colors, Balance teams, Players vs AI, AIs in 2/3/4 teams, Free-for-all;
    │   │   │     Bulk Seat Actions list: Fill with AI (Easy/Normal/Hard/random), Open closed seats, Remove all AI (VERA)
    │   │   ├─ Map preview (click enlarges)
    │   │   ├─ Start Game / Back
    │   │   ├─ Game Options box: Superweapon Limit (Off, 2–20)【[VERA] SuperweaponLimit】, Tech Level (1–10), Bases, Fog of War,
    │   │   │     Multi-Engineer, Harvester Truce【[Skirmish] TechLevel / Bases / FogOfWar / MultiEngineer / HarvesterTruce】,
    │   │   │     Terrain Deformation【[VERA] TerrainDeformation】, Allow cheat codes【[VERA] SkirmishCheats】, OK
    │   │   └─ Choose Map
    │   │       ├─ Game type list (incl. Favorites), map list, search field, Add/Remove Favorite【MapFavorites.txt】
    │   │       ├─ Use Map / Cancel
    │   │       └─ Create Random Map
    │   │           ├─ Basic: Environment, Time of Day, Theater, Map Size (incl. VERA's Huge to Colossal, 4 sizes), Resources, Players (2–120), Urban Areas (Ares only)
    │   │           ├─ Advanced (2 pages, 13 sliders 0–100): Water, Hills, Buildings, Vegetation, Ore Fields, Plateau Size, Accessibility;
    │   │           │     Tech Buildings, Derelicts, Damage, Civilians, Animals, Neutral Defenders
    │   │           ├─ Extras (3 pages): Share Code, Use a Code, Previous Map, My Preset【Maps/VeraPreset1..5.vpr】;
    │   │           │     Ore Fields, Towns, Base Room, Sea Access, Fair Derricks, Centre Gems, Roads, Mood, War Damage, Countryside, Landmark, Town Fences
    │   │           ├─ Buttons: Surprise Me, Preview Map, Use Map, Save/Load/Delete Map, Export Map (.map),
    │   │           │         Fair Starts On/Off, Presets (1v1 Duel / 30-Player Brawl / City War / Islands / Team Battle / My Preset),
    │   │           │         Basic/Advanced/Extras switch, Cancel
    │   │           └─ Seed browser: list, description, Load/Save/Delete, Back【*.SED in the Maps folder】
    │   └─ Main Menu
    │
    ├─ Network (LAN)
    │   ├─ Lobby: name, Observe checkbox【[MultiPlayer] ObserverMode】, games list (double-click joins), players list, chat, New, Join, Main Menu
    │   ├─ Create Game box: Max players (2–30), Allow spectators (both this run only), OK/Cancel
    │   └─ Game room (see below)
    │
    ├─ WW Online
    │   ├─ Entry: Play as Guest (a generated GuestNNNNN name, no account), Sign In and Play
    │   │   └─ Sign In and Play → Sign-in: Username【[VERA] OnlineName】, Password, Remember password【Account.json】, Play, Back
    │   │       └─ Popups: Create Account → verification code; Forgot Password → reset password; Delete Account
    │   └─ Online lobby
    │       ├─ Games list, players list (click opens the player card), Name/Ping sort, Refresh, Observe checkbox, chat, Emote
    │       ├─ Create Game: room name, password, max players, allow spectators, limit screen resolution, ranked game, lobby watching (Delayed/Off/Live) (all this run only)
    │       ├─ Join Game (a password-protected room opens the channel password box)
    │       ├─ Join Any Game: joins the first listed game with a free seat and no password, else opens Create Game
    │       ├─ Under the games: search (game name or map), Hide full, Hide locked (this run only)
    │       ├─ Quick Match: progress and Cancel only, no preferences
    │       ├─ WOL Options: Play Music【[WOnline] LobMusic】, Translate chat into【[VERA] TranslateChat】,
    │       │     Translate in matches【[VERA] TranslateMatches】, Sound Options, OK/Cancel
    │       ├─ Player card: Message, Add/Remove Buddy, Full Profile (opens the web page), Change Country (own card only)【[VERA] OnlineLocale】, Close
    │       └─ Page dialog / Page Received dialog
    │
    │   Game room (shared by LAN and online)
    │   ├─ Right-hand buttons: Start Game (host), Game Options, Choose Map (host), Lobby (online only), Back
    │   ├─ Each roster row: Player (Open/Closed/AI/Kick/Give Seat/Move to Spectators), Side, Color, Start, Team; host can drag rows between teams; Previous/Next page
    │   ├─ Team bar (host): Teams, Room size, Quick Team Setup list (Team Starts, Team Colors, Balance teams online,
    │   │     the quick teams), Bulk Seat Actions list (Fill with AI, Close all, Open closed seats, Remove all AI);
    │   │     each group has a Join/Watch/Join Queue button, and the host also gets Add AI
    │   ├─ Co-op difficulty, chat; with a missing map: Download / Leave
    │   └─ Room Game Options popup, two pages:
    │       ├─ speed, credits, unit count, Tech Level, the five retail checkboxes, Bases, Fog of War,
    │       │     Multi-Engineer, Harvester Truce; More Options
    │       └─ Superweapon Limit, Destroyable Bridges, In-game Allying, No Yuri, No France, No Spy, No Stolen Tech,
    │             Terrain Deformation, Building Production Queue; Main Options
    │       【retail items in [LAN] or [WonlinePref]; VERA's additions this run only】
    │
    ├─ Movies & Credits: Sneak Peeks, Play Movies → movie list (Play Movie/Back), View Credits, Main Menu
    │
    ├─ Options (6 pages, see the table below)
    │   ├─ Keyboard: category, command list, shortcut capture, Assign, Reset All【[Hotkey]】
    │   ├─ Mods (not in the web build): mod list, Use This Mod【config.toml [paths] mod; restarts】,
    │   │   Open Mods Folder, Check Files, New Mod
    │   ├─ Check for Updates → updater dialogs (checking / up to date / new version: Update, Skip Version, Later / download progress)
    │   └─ Main Menu (saves and returns)
    │
    ├─ Exit Game → confirmation (OK saves then quits / Cancel)
    │
    └─ Front-end Esc menu (VERA's own; Esc on the main menu, Single Player, Skirmish, Choose Map and similar pages)
        Options, Exit Game (quits at once, no confirmation), Cancel, Full Screen, Performance Stats, Language, Set Window Size (desktop only)
```

### Optionsfenster (gemeinsam mit dem Hauptmenü und dem Spiel)

| Seite | Einstellungen【Speicher】 |
|---|---|
| **Anzeige** | Zoom【[VERA] Zoom】, Anzeige (Monitor)【[VERA] Display】, Grafik-API【[VERA] GraphicsAPI】*(Nur Windows, nächster Start)*, Farbsehen【[VERA] ColorVisionMode】, Team-Farbstärke 1–10【[VERA] HouseColorStrength】*(in einer Übereinstimmung gesperrt)*, Visuelle Details (Niedrig/Hoch)【[Optionen] DetailLevel】, Vollbild【[VERA] Vollbild】, VSync【[VERA] VSync】*(nicht im Web-Build)*, Hohe Aktualisierungsrate im Kampf【[VERA] HighRefreshRateInBattle】*(nicht im Web-Build)*, Original 4:3-Form【[VERA] OriginalShape】, Leistungsstatistiken *(nicht gespeichert)* |
| **Spieloptionen** | Schwierigkeitsgrad【[Optionen] Schwierigkeit】*(in einem Spiel gesperrt)*, Umschalt-Klick-Stapelwarteschlange【[VERA] ShiftQueue】, Bauproduktionswarteschlange【[VERA] BuildingProductionQueue】*(nächstes Spiel)*, Original-KI【[VERA] OriginalAI】*(nächstes Scharmützel; [VERA-KI](vera-ai.md))*, Automatische Reparatur【[VERA] AutoRepair】, Ares (Auto/Ein/Aus)【[VERA] Ares】*(nächster Start)*, Benutzerdefiniertes Endspiel-Banner / Ergebnis / Film【[VERA] CustomEndGameBanner / Score / Movie】, Commander Clips【[VERA] CommanderFeedback】 |
| **UI-Optionen** | Seitenleistengröße (Normal/Groß/XL)【[VERA] Seitenleiste】, Seitenleistenspalten 2–5【[VERA] Seitenleistenspalten】, HD-Radar【[VERA] HdRadar】, Glatte Seitenleiste【[VERA] SmoothSidebar】, Gesundheitsleisten (Original/Alle Einheiten/Alle Einheiten nicht voll)【[VERA] Gesundheitsleisten】, Tooltips【[Optionen] ToolTips】, Ziellinien【[Optionen] UnitActionLines】, Versteckte Objekte anzeigen【[Options] ShowHidden】, Kompakte Super-Timer【[VERA] CompactSuperTimers】, Gruppierte Super-Timer【[VERA] GroupedSuperTimers】, Detaillierter EVA-Text【[VERA] DetailliertEvaText】, Komforthilfe【[VERA] ConvenienceHelp】; Schaltfläche: Layout bearbeiten *(nur Übereinstimmung)* |
| **Audiooptionen** | Musiklautstärke【[Audio] ScoreVolume】, Tonlautstärke【[Audio] SoundVolume】, Sprachlautstärke【[Audio] VoiceVolume】 |
| **Steuerelemente** | Scrollrate【[Optionen] ScrollRate】, Rechtsklick-Scrollen (Gleiten/Ziehen/Ziehen, umgekehrt)【[Options] ScrollMethod】*(nicht im Web- oder Android-Build)*, Rechtsklick-Befehle【[VERA] RightClickOrders】, Minimap-Beacons【[VERA] MinimapBeacons】, Mausrad-Zoom【[VERA] MouseWheelZoom】, Cursor am Fenster sperren【[VERA] LockCursor】 |
| **Allgemein** | Sprache【[VERA] Sprache】, Ursprünglicher YR-Stil【[VERA] YROriginalStyle】, Glatte Online-Menüs【[VERA] SmoothOnlineMenus】, HD-Kartenvorschauen【[VERA] HdMapPreviews】*(nicht im Web-Build)*, VERA-Symbol【[VERA] VeraIcon】, Einführung überspringen【[VERA] SkipIntro】*(nächster Start)*, Zeichenfolgentasten anzeigen【[VERA] ShowStringKeys】; Schaltfläche: Nach Updates suchen *(in einem Match gesperrt, nicht im Web-Build)* |

Die hohe Bildwiederholfrequenz im Kampf ist standardmäßig deaktiviert. Schalten Sie es im Display ein oder stellen Sie `HighRefreshRateInBattle=yes` unter `[VERA]` in `VERA.INI` ein. Wenn VSync ein- oder ausgeschaltet ist, kann das Schlachtfeld mit der Bildwiederholfrequenz des Monitors zeichnen, wenn die Zeichnung schnell genug ist. Dadurch kann die Bewegung der Einheit reibungsloser erfolgen und mehr GPU-Zeit beansprucht werden.

Unter Windows wählt die Grafik-API-Liste der Anzeigeseite oder `GraphicsAPI=` unter `[VERA]` in `VERA.INI` den Renderer für den nächsten Start aus: `opengl` startet im OpenGL-Kompatibilitätsmodus und `vulkan` oder `dx12` fragt nur nach dieser API. Wenn die von Ihnen genannte API nicht gestartet werden kann, sagt das Spiel dies in einem Feld und startet in einem anderen, wobei ein Feld übersprungen wird, das bei einem früheren Start fehlgeschlagen ist. Die Standardeinstellung `auto` lässt das Spiel wählen. Wenn ein Vulkan- oder DirectX 12-Start hängt oder das Grafikgerät verliert, versucht der nächste automatische Start die andere API und zeichnet den Fehler in `GraphicsLostAtStart.txt` neben `VERA.INI` auf. Wenn keine API eine Hardware-GPU findet, versucht das Spiel OpenGL. Die Umgebungsvariable `WGPU_BACKEND` hat Vorrang. In der Sprachliste oben steht `[VERA] Language=`, die Sie auch manuell bearbeiten können.

Rechtsklick-Scrollen wählt, wie ein Ziehen mit gedrückter rechter Maustaste das Schlachtfeld verschiebt. Gleiten, die Art des Originalspiels und die Vorgabe, scrollt weiter, solange der Zeiger vom Druckpunkt entfernt ist, und umso schneller, je weiter. Ziehen bewegt die Karte um die Mausbewegung, hält an, sobald die Maus stillsteht, und setzt den Zeiger zurück auf den Druckpunkt (unter macOS bleibt der Zeiger beim Ziehen stehen); Ziehen, umgekehrt bewegt die Karte in die Gegenrichtung, als zöge man sie. Das sind `ScrollMethod=0`, `1` und `2` des Originalspiels unter `[Options]` in `VERA.INI`; die Scrollrate gilt für alle drei. Wo das Spiel den Zeiger nicht versetzen kann, etwa unter Wayland, und wenn das Ziehen mit einer Berührung beginnt, gleitet es. Ziehen braucht einen Zeiger, den das Spiel versetzen oder festhalten kann: Mit einem Grafiktablett, über Remotedesktop oder mit der Mausintegration einer virtuellen Maschine kann der Zeiger unter die Hand zurückspringen und die Karte weiterlaufen; nutzen Sie dort Gleiten.

## 2. In einem Spiel

```
In a match
├─ In-game menu (Esc or the sidebar Options tab; pauses the local game while open)
│   ├─ Game Controls page (always shown first)
│   │   Game Speed【[Options] GameSpeed】, Scroll Rate, the three volumes, Target Lines, See Hidden Objects, Tooltips
│   │   Buttons: Set Window Size (desktop only), Keyboard, Sound
│   ├─ Options column: Keyboard + the 6 Options pages above (no Mods) + Back
│   │   Online matches add "Internet Game Controls": Connection, Game Speed (this run only, sent on Resume)
│   ├─ Sound page: the three volumes, Shuffle / Repeat【[Audio] IsScoreShuffle / IsScoreRepeat】, track list, Play, Stop, Back
│   ├─ Keyboard page (same as the front end)
│   ├─ Load / Save / Delete Game (single player only): save list, save name, confirmation
│   ├─ Abort Mission → Leave / Restart (campaign) or Observe (network) / Resume Mission
│   │      In a WOL tournament this is Surrender instead: OK / Cancel
│   ├─ Pause All Players / Resume All Players (relay matches only)
│   └─ Resume Mission (shows "Return to Game" with shared pause)
├─ Diplomacy (sidebar Diplomacy tab or Tab): Allies and Chat checkboxes per player;
│     Taunts On【[MultiPlayer] LANTaunts / WOLTaunts】; Return
│   └─ In campaign and co-op the tab opens the Mission Briefing instead (Return only)
├─ Page dialog (U, WOL only)
├─ Reconnect / kick dialog (opens when a player stalls): propose removing a player, Quit Game
├─ Layout edit (Ctrl+Alt+E or Edit Layout on UI Options): drag interface parts, Save【veraui.ini】/ Reset; Esc cancels
├─ Command bar: Beacon, Planning Mode, hide/show
├─ Hotkeys that change a setting:
│   Ctrl+Alt+F Performance Stats, Alt+Enter Full Screen, Ctrl+Alt+L Lock Cursor, Ctrl+Alt+K Show String Keys,
│   Ctrl+Alt+H Convenience Help,
│   Ctrl+Alt+T superweapon building timers【[VERA] SuperweaponBuildingTimers; no Options control】,
│   Alt+A relation colours; /pause and /resume in chat drive the shared pause
└─ Result screens
    ├─ Skirmish / multiplayer score, campaign score: Continue only
    ├─ Co-op campaign results: Continue / Quit, chat
    └─ Campaign defeat: replay? (Yes / No)
```

## 3. Legacy-Seiten, die Spieler nicht erreichen können

Diese Retail-Seiten werden nur im Diagnoseerfassungsmodus (`native_shell_ui`) geöffnet und werden daher in den obigen Listen nicht aufgeführt:

- WOL-Begrüßungsseite, Legacy-Anmeldung, Meine Informationen, Buddy-Liste, Gebietsschema-Seite
- Die Clan-, Turnier-, News- und Seitenschaltflächen sowie die Kanalliste der Legacy-Lobby
- Die Retail-LAN- und Online-Raumseiten
- Die 8 Kontrollkästchen für WOL-Optionen im Retail außer „Musik abspielen“.

## 4. Bekannte Probleme

Entfernen Sie hier ein Element, sobald es repariert ist.

**Eine Einstellung, mehrere Einstiegspunkte**

- Die drei Lautstärken werden an vier Stellen angezeigt: auf der Seite „Audiooptionen“, auf der Seite „Spielsteuerung im Spiel“, auf der Seite „Sound“ und in den Soundoptionen unter „WOL-Optionen“.
- Scrollrate, Ziellinien, Versteckte Objekte anzeigen und Tooltips werden sowohl auf der Spielsteuerung als auch auf einer Optionsseite angezeigt.
- In einem Spiel verfügt die Tastaturseite über drei Einstiegspunkte.
- Vollbild, Leistungsstatistiken und Sprache finden Sie sowohl im Front-End-Esc-Menü als auch in den Optionen.
- Bei Online-Spielen gibt es zwei Schieberegler für die Spielgeschwindigkeit, die unterschiedlich wirken und unterschiedliche Bereiche haben.

**Ein Regelsatz, dreimal gespeichert**

- Scharmützel, LAN-Räume und Online-Räume verfügen jeweils über ihr eigenes Kurzspiel, Kisten, Credits usw.: in `[Skirmish]`, `[LAN]` und `[WonlinePref]`.
- Die eigenen Ergänzungen des Raums (Länderverbote, Brücken, Verbündete) und sein Superwaffenlimit, Geländeverformung und Gebäudeproduktionswarteschlange werden nie gespeichert, wenn sie im Raum geändert werden.
- Raumname, Ranglistenspiel, Beobachtung in der Lobby und maximale Spieleranzahl werden zurückgesetzt, wenn das Spiel neu startet.

**Änderungen wurden nicht gespeichert oder der angezeigte Status ist veraltet**

- Änderungen auf der In-Match-Sound-Seite werden nicht sofort in VERA.INI geschrieben; Sie warten auf eine spätere vollständige Speicherung.
- Nachdem Strg+Alt+L den Cursor gesperrt hat, folgt das Kontrollkästchen Optionen nicht.
- Das Kontrollkästchen Beobachten der Online-Lobby wird nur durch WOL-Optionen OK gespeichert.
- Wenn Sie von „Optionen“ zu „Tastatur“ und zurück wechseln, werden frühere Optionsänderungen nicht in die Datei geschrieben.

**Kein Effekt oder Entwicklerfunktionen werden den Spielern angezeigt**

- Ares, Skip Intro, Original YR Style, HD Map Previews und Smooth Online Menus können in einem Match geändert werden, haben dort aber keine Wirkung.
- Der Schwierigkeitsgrad ist in einem Match immer ausgegraut.
- Commander Clips sind nur im Scharmützel von Bedeutung, werden aber auch im LAN-Menü im Spiel angezeigt.
- Leistungsstatistiken, Show String Keys und Skip Intro sind entwicklerorientiert, befinden sich jedoch in den Player-Menüs.
- Die 4 versteckten Codes des Hauptmenüs (PENGO, THETEAM, HIRES, TOGGLE) geben einen Ton ab, haben aber keine Wirkung.

**Inkonsistentes Verhalten**

- Das Exit Game des Front-End-Esc-Menüs wird ohne Bestätigung beendet; Zuerst wird im Hauptmenü nach Spiel beenden gefragt.
- Der Titel „Spieloptionen“ des In-Game-Menüs hat denselben Namen wie die Seite „Spieloptionen“ in der Spalte „Optionen“, bei der es sich um eine andere Seite handelt.
- Esc öffnet das In-Game-Menü, schließt es jedoch nie; auf der Tastaturseite löscht Esc stillschweigend nicht gespeicherte Tastenzuweisungen.

**Fehlende oder ineffektive Funktionen**

- Quick Match hat keine Präferenzen; die Seite „Meine Informationen“, auf der sie festgelegt wurden, ist nicht erreichbar.
- Freunde können nur über die Spielerkarte hinzugefügt werden; es gibt keine Buddy-Listenseite.
- Die Suche nach Updates schlägt unter Android immer fehl.
- Zum Überspringen der Intro-Filme, zum Beenden des Abspanns und zum Öffnen des Esc-Menüs ist die Esc-Taste erforderlich, die ein reiner Touch-Player möglicherweise nicht hat.
