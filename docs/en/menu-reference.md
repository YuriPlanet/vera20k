---
layout: default
title: Menu reference
---

# Menu reference

[简体中文](../zh-CN/menu-reference.md) · **English**

Every page and menu a player can open, in or out of a match, read from the source code.
Where the code disagrees with this page, the code is right; fix this page in the same change.

**Notes**

- Retail labels (keys starting `GUI:`, `STT:`, `TXT_`) come from the player's `ra2md.csf`. VERA's own labels come from `src/i18n/vera20k.en.ini`.
- 【】 gives where a value is saved. A `[Section] Key` with no file named is in VERA.INI.
- "This run only" means the value lives in memory and resets when the game restarts.

## 1. Outside a match

```
Launch
├─ EA logo / intro movie (only Esc skips them; the intro plays on the first launch only)
├─ Startup splash (at least 6 s, no controls)
├─ Startup failure card (game files not found / menu failed to load / VERA.INI unreadable / settings folder unusable)
│   ├─ Quit
│   └─ Import Game Files (Android only) → Choose Folder / Choose ZIP / Cancel / Close
├─ Update offer (desktop only, appears before the main menu at startup, or once it is idle): Update or Download / Skip Version【[VERA] SkipUpdate】/ Later
│
└─ Main Menu
    ├─ Single Player
    │   ├─ New Campaign → campaign selection: Allied / Soviet emblem (click to start), Difficulty slider (Easy/Normal/Hard)【[Options] Difficulty】, Back
    │   ├─ Load Saved Game (greyed with no saves): save list (double-click loads), Load, Back
    │   ├─ Skirmish setup
    │   │   ├─ Player name【[MultiPlayer] Handle】
    │   │   ├─ Each row (8 shown, up to 120 slots): Side, Color, Start, Team; computer rows add AI (None/Easy/Normal/Hard, then each bot module in the Bots folder (VERA))
    │   │   │     The player's own Side list ends with Observer (VERA): watch two or more computer players play each other
    │   │   ├─ Sliders: Game Speed (incl. 90 ticks/s and Unlimited), Credits (5000–10000, plus 30000 and 100000), Unit Count
    │   │   ├─ Checkboxes: Short Game, MCV Repacks, Crates Appear, Super Weapons, Build Off Ally
    │   │   │     【all of the above in [Skirmish]; the rows in SkirmishSetups.ini】
    │   │   ├─ Setup tools
    │   │   │     Quick Team Setup list (Team Starts, Assign AI starts in order, Team Colors, Balance teams, Players vs AI, AIs in 2/3/4 teams, No teams),
    │   │   │     Bulk Seat Actions list (Fill with AI, Open closed seats, Remove all AI),
    │   │   │     Setups button and, in widescreen, Switch Layout
    │   │   │     row numbers appear when the player roster scrolls past 8 rows
    │   │   ├─ Map preview (click enlarges)
    │   │   ├─ Start Game / Back
    │   │   ├─ Game Options
    │   │   │     Tech Level (1–10)【[Skirmish] TechLevel】, Bases, Fog of War, Multi-Engineer, Harvester Truce, No Harvester Auto-Attack
    │   │   │     【[Skirmish] Bases / FogOfWar / MultiEngineer / HarvesterTruce / NoHarvesterAutoAttack】,
    │   │   │     Superweapon Limit (Off, 2–20)【[VERA] SuperweaponLimit】 with a dedicated final **Superweapons** page for per-weapon limits,
    │   │   │     Upgrade Crate Limit (Off, 2–1024)【[Skirmish] UpgradeCrateLimit】, Extra Upgrade Crates【[Skirmish] ExtraUpgradeCrates】,
    │   │   │     Longer Queues (Off, 50, 100, 250, 500, 1000)【[VERA] ProductionQueueLimit】, including the active order,
    │   │   │     Terrain Deformation【[VERA] TerrainDeformation】, Allow cheat codes【[VERA] SkirmishCheats】,
    │   │   │     Fix Original Gameplay Bugs【[VERA] FixOriginalBugs】, Unit Rebalance【[VERA] UnitRebalance】, VERA20K Pathfinding【[VERA] RetailPathfinding, inverted】,
    │   │   │     Building Production Queue【[VERA] BuildingProductionQueue】, Auto Repair【[VERA] AutoRepair】,
    │   │   │     Dropships【[VERA] DropshipLoadout】
    │   │   │     Previous / Next page (or Left/Right/PageUp/PageDown/mouse wheel when multiple pages are active); click outside or press Esc/Enter to save and close
    │   │   └─ Choose Map
    │   │       ├─ Game type list (incl. Favorites and Online Maps on native builds), map list, search field, Add/Remove Favorite【MapFavorites.txt】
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
    │       ├─ Under the games: search (game name or map), Hide full, Hide locked (this run only)
    │       ├─ Quick Match: progress and Cancel only, no preferences
    │       ├─ WOL Options: Play Music【[WOnline] LobMusic】, Translate chat into【[VERA] TranslateChat】,
    │       │     Translate in matches【[VERA] TranslateMatches】, Sound Options, OK/Cancel
    │       ├─ Player card: Message, Add/Remove Buddy, Full Profile (opens the web page), Change Country (own card only)【[VERA] OnlineLocale】, Close
    │       └─ Page dialog / Page Received dialog
    │
    │   Game room (shared by LAN and online)
    │   ├─ Right-hand buttons: Start Game (host), Choose Map (host), Game Options, Lobby (online only), Back
    │   ├─ Each roster row: Player (Open/Closed/AI/Kick/Give Seat/Move to Spectators), Side, Color, Start, Team; host can drag rows between teams; Previous/Next page
    │   ├─ Team bar (host): Teams, Room size, Quick Team Setup list (Team Starts, Team Colors, Balance teams online,
    │   │     the quick teams), Bulk Seat Actions list (Fill with AI, Close all, Open closed seats, Remove all AI);
    │   │     each group has a Join/Watch/Join Queue button, and the host also gets Add AI
    │   ├─ Co-op difficulty, chat; with a missing map: Download / Leave
    │   ├─ Host chat command `/hc`: each player's own starting credits, shown after the name in the roster
    │   │     (`/hc 9050/10950` in seat order, `/hc -950` or `/hc +950` between two players, `/hc off`)
    │   └─ Room Game Options popup, two pages:
    │       ├─ speed, credits, unit count, Tech Level, the five retail checkboxes, Bases, Fog of War,
    │       │     Multi-Engineer, Harvester Truce, No Harvester Auto-Attack, VERA20K Pathfinding, More Options
    │       └─ Superweapon Limit, Destroyable Bridges, In-game Allying, No Yuri, No France, No Spy, No Stolen Tech,
    │             Terrain Deformation, Building Production Queue, Fix Original Gameplay Bugs, Unit Rebalance, Dropships,
    │             Computer Takeover; Main Options
    │       【retail items in [LAN] or [WonlinePref]; VERA's additions this run only】
    │
    ├─ Movies & Credits: Sneak Peeks, Play Movies → movie list (Play Movie/Back), View Credits, Main Menu
    │
    ├─ Options
    │   ├─ Display, Game Options, UI Options and Audio Options
    │   ├─ Enhancements, Experimental, Extensions and General
    │   ├─ Keyboard: category, command list, shortcut capture, Assign, Reset All【[Hotkey]】
    │   ├─ Mods (not in the web build): list of mods and mixes, Play【VERA.INI [Paths] Mod, [MultiMod]; restarts】, Delete;
    │   │   Mix Mods / Edit Mix → Add to Mix or Remove from Mix, Move Up, Move Down, Create Mix / Save Mix【[ModMix1]…】, Back;
    │   │   Get Mods (desktop only) → the mods in VERA20k's library: Download or Uninstall, Back;
    │   │   Add Mod → import ZIPs or folders, or Make Your Own; Open Mods Folder
    │   ├─ Check for Updates → updater dialogs (checking / up to date / new version: Update, Skip Version, Later / download progress)
    │   └─ Main Menu (saves and returns)
    │
    ├─ Exit Game → confirmation (OK saves then quits / Cancel)
    │
    └─ Front-end Esc menu (VERA's own; Esc on the main menu, Single Player, Skirmish, Choose Map and similar pages)
        Options, Exit Game (quits at once, no confirmation), Cancel, Full Screen, Language, Performance Stats and Set Window Size (desktop only)
```

### Options window (shared by the main menu and the match)

| Page | Settings【storage】 |
|---|---|
| **Display** | Zoom【[VERA] Zoom】, Display (monitor)【[VERA] Display】, Graphics API【[VERA] GraphicsAPI】*(Windows only, next start)*, Color Vision【[VERA] ColorVisionMode】, Team Color Strength 1–10【[VERA] HouseColorStrength】*(locked in a match)*, Visual Details (Low/High)【[Options] DetailLevel】, Full Screen【[VERA] FullScreen】, VSync【[VERA] VSync】*(not in the web build)*, High refresh rate in battle【[VERA] HighRefreshRateInBattle】*(not in the web build)*, Original 4:3 Shape【[VERA] OriginalShape】, Performance Stats *(not saved)* |
| **Game Options** | Shift-Click Batch Queue【[VERA] ShiftQueue】, Building Production Queue【[VERA] BuildingProductionQueue】*(next game)*, Auto Repair【[VERA] AutoRepair】, Ares (Auto/On/Off)【[VERA] Ares】*(next launch)* |
| **UI Options** | Sidebar size (Normal/Large/XL)【[VERA] Sidebar】, Sidebar Columns 2–5【[VERA] SidebarColumns】, HD Radar【[VERA] HdRadar】, Health Bars (Original/All/Damaged Only)【[VERA] HealthBars】, Tooltips【[Options] ToolTips】, Target Lines【[Options] UnitActionLines】, See Hidden Objects【[Options] ShowHidden】, Compact Super Timers【[VERA] CompactSuperTimers】, Grouped Super Timers【[VERA] GroupedSuperTimers】, Detailed EVA Text【[VERA] DetailedEvaText】, EVA Notification Compensation (Off/Low 4 per 10s/Medium 2 per 10s/High 1 per 10s)【[VERA] EvaNotificationCompensation】, Convenience Help【[VERA] ConvenienceHelp】, Teammate Cursors【[VERA] TeammateCursors】; button: Edit Layout *(match only)* |
| **Audio Options** | Output Device【[VERA] AudioOutput】*(not in the web build)*, Music Volume【[Audio] ScoreVolume】, Sound Volume【[Audio] SoundVolume】, Voice Volume【[Audio] VoiceVolume】, Mix Edition Playlists【[VERA] MixEditionPlaylists】*(off by default: Yuri's Revenge plays only `THEMEMD.INI`'s songs and RA2 Mode only `THEME.INI`'s; on, each also plays the other edition's songs)*, Distance Sound【[VERA] DistanceSound】*(on by default: explosions, wrecks and crashes on ground the player can see carry further, and the battle gets quieter as the camera zooms out; off, the original sound)* |
| **Controls** | Scroll Rate【[Options] ScrollRate】, Right-Click Orders【[VERA] RightClickOrders】, Minimap Beacons【[VERA] MinimapBeacons】, Mouse Wheel Zoom【[VERA] MouseWheelZoom】, Mouse Wheel Unit Queue【[VERA] ScrollWheelQueue】, Touch Controls【[VERA] TouchControls】*(Android only, next battle)*, Lock Cursor to Window【[VERA] LockCursorInMatch】*(during a match, freed while the in-game menu is open; the browser page's `?lock-cursor=on|off`, or `VERA20K_LOCK_CURSOR=on|off` when the game starts, sets it and saves it)* |
| **General** | Language【[VERA] Language】, Original YR Style【[VERA] YROriginalStyle】, Smooth unit movement【[VERA] RenderInterpolation】, Smooth Online Menus【[VERA] SmoothOnlineMenus】, Widescreen Menus【[VERA] WideMainMenu】, HD Map Previews【[VERA] HdMapPreviews】*(not in the web build)*, VERA Icon【[VERA] VeraIcon】, Skip Intro【[VERA] SkipIntro】*(next launch)*, Show String Keys【[VERA] ShowStringKeys】; button: Check for Updates *(locked in a match, not in the web build)* |

EVA Notification Compensation is off by default and keeps the current audio path unchanged. Low (4 per 10s), Medium (2 per 10s) and High (1 per 10s) throttle EVA voice lines and paired alert sounds (such as the base-under-attack siren) to the listed per-10-seconds budget while radar pings and text notifications stay visible; any non-Off level effectively enables Detailed EVA Text. Victory and defeat lines, superweapon warnings and a map's scripted speech are never limited.

High refresh rate in battle is off by default. Turn it on in Display or set `HighRefreshRateInBattle=yes` under `[VERA]` in `VERA.INI`. With VSync on or off, the battlefield can draw at the monitor's refresh rate when drawing is fast enough. This can make unit movement smoother and use more GPU time.

Turn on **Fog of War** in a skirmish or as the host of a LAN or online match. All players start with the terrain explored under mist. Fine wisps drift inside the mist, and the sight boundary glides as forces move. The host’s choice applies to everyone without a separate graphics setting.

In Fog of War, infantry and vehicles see 50% farther and aircraft see 75% farther. For example, a tank with sight 8 can spot enemies 12 cells away. Attack dogs and Terror Drones keep their usual sight. Building sight, exploration and weapon ranges stay the same.

An enemy building you've seen leaves a dim, still image when you lose sight of it. Even if the enemy sells it, the image stays until you see the site again. It gives no live information about the building. Loading a game or switching players clears these images.

Loading a save preserves the terrain you have explored. Authored campaigns retain their own discovery rules. The optional `TranslucentFog=yes` setting under `[VERA]` in `VERA.INI` still selects translucent rendering in other modes. It defaults to `no`.

Set `GroupCreditsDigits=yes` under `[VERA]` in `VERA.INI` to group the sidebar money counter in threes (for example, `12 345 678`). The setting defaults to `no`.

Four `[VERA]` keys in `VERA.INI` need a mod's or map's own data and have no menu control: `CustomEndGameBanner`, `CustomEndGameScore` and `CustomEndGameMovie` (default `no`, see [End-game screens](ini-end-game-screens.md)) and `CommanderFeedback` (default `yes`, see [Commander personalities](ini-commander-personalities.md)).

**VERA20k Extended** enables the Unit Command Panel. Select a unit to see its portrait, health and orders. With a mixed selection, the drawer shows each type with its count and the orders they share. Click a portrait to isolate that type. Drag the title bar up to float the drawer or down to dock it. Drag its left edge to resize it. The arrow in the title bar also switches between docked and floating views. The close button clears the selection.

In Extended local skirmishes, select a radar building or Skywarden to see its coverage in green. Hills block the signal and other friendly stations show a dimmer field. A powered radar building has a 30-cell radius. Select a site during placement to preview its range. An amber edge marks a station without a working link.

Select Skywarden and drag **Hold** to aim. **Spin** keeps the array turning. **Auto** chooses a direction and an arc, switches to air tracking when it acquires aircraft and restores the ground display when it loses the last track.

**Air Track** searches for aircraft at up to 1.5 times the ground range. Skywarden can track three aircraft at once. Each beam follows a live contact, and the panel shows how many tracks are in use. Ground coverage and ground contacts stay hidden in this mode, even while searching.

In a local skirmish, the lamp on top of your Skywarden’s antenna shows its tilt: green when low, as for ground coverage, and amber when raised, as for aircraft. The **Tilt** arrows change it too. It goes dark when the radar is off or the antenna is level.

Click **Arc** to cycle through Auto, 120° (30 cells on the ground), 90° (36 cells) and 60° (45 cells). The corresponding air ranges are 45, 54 and 67.5 cells. Expand the panel to see range and returns. **Pin map** keeps combined coverage visible after deselection. EMP, transport and loss of the radar link interrupt scanning.

Diamonds mark unidentified contacts. After you spot a unit, its class symbol and a translucent silhouette follow its approximate radar position in the fog. The silhouette turns with the radar track. If you lose both sight and radar, it disappears. A fresh radar contact starts as a diamond until you spot the unit again.

Ordering an attack on a contact targets the reported ground cell. The faint moving waves show coverage. Ground contacts refresh when the radar scans them.

With **Fog of War** on, a powered **Spy Satellite Uplink** reveals a different strip every game minute. A faint blue tint on the minimap shows the area in view. Fog returns about six seconds after the satellite passes each point.

The unit panel and local radar coverage default to off in the original game. To override a mod's defaults, set `UnitCommandPanel` or `RadarCoverage` to `yes` or `no` under `[VERA]` in `VERA.INI`. Remove the key to follow the selected mod again.

The following campaign options in `[VERA]` in `VERA.INI` all default to `no`:

- `CampaignWideLayout=yes` places the objectives beside the mission artwork with a glass progress bar on 16:9 displays. Original Shape, incompatible artwork or text that does not fit keeps the classic layout.
- `CampaignFactionColors=yes` uses fixed faction colors for the wide screen, campaign trigger messages and the player's credits. This overrides the mod's side message color (`MessageTextColor=`). Explicit script colors take precedence. Digit grouping remains independent.
- `CampaignWaitForInput=yes` waits for a key press, mouse click or tap after loading a new offline single-player campaign mission with the wide layout active. Network and co-op games, spectators, replays and saved-game loads start as usual.

On Windows, the Display page's Graphics API list, or `GraphicsAPI=` under `[VERA]` in `VERA.INI`, picks the renderer for the next start: `opengl` starts in OpenGL compatibility mode, and `vulkan` or `dx12` asks for that API alone. If the API you name cannot start, the game says so in a box and starts on another, skipping one that failed at an earlier start. The default, `auto`, lets the game choose. If a Vulkan or DirectX 12 startup hangs or loses the graphics device, the next automatic start tries the other API and records the failure in `GraphicsLostAtStart.txt` beside `VERA.INI`. If neither API finds a hardware GPU, the game tries OpenGL. On a Mac whose graphics driver cannot build some of the game's shaders, as on some older Intel graphics, the game draws the way OpenGL compatibility mode does, by itself. The `WGPU_BACKEND` environment variable takes precedence. The Language list above writes `[VERA] Language=`, which you can also edit by hand.

The Audio page's Output Device list picks where the music and sound play. Its first row, `<device> (Default)`, follows the system's default output: change the default in the system's sound settings and the game moves within a second. The rows under it pin one device by its id, saved as `AudioOutput=` under `[VERA]` in `VERA.INI` (blank is the default row). A pinned device that is unplugged stays picked: the game plays on the default until it is back. Sounds playing at a move are cut; the song plays on from where it was.

## 2. In a match

In campaign and skirmish, **Game Controls** shows seven tabs on the right. Network matches have five shortcuts and the full Options pages. **Sound** opens Themes and the volume sliders. Choose the output device beside Language in **General** on supported platforms.

```
In a match
├─ In-game menu (Esc or the sidebar Options tab; pauses the local game while open)
│   ├─ Game Controls → Game Speed【[Options] GameSpeed】, Scroll Rate, Target Lines, See Hidden Objects, Tooltips
│   │   ├─ Sound → Themes, music, sound and voice volume, track list, Play / Stop【[Audio] InGameMusic】, Shuffle / Repeat【[Audio] IsScoreShuffle / IsScoreRepeat】
│   │   ├─ Keyboard → key bindings
│   │   ├─ Display → Display Options, including Set Window Size beside Zoom (desktop)
│   │   ├─ Gameplay → Game Options, including Connection and Game Speed in non-relay Internet matches (sent on Resume)
│   │   ├─ General → language, menus, startup, Experimental and the audio output device in single player
│   │   │      Experimental: New chat box【[VERA] ChatBox】, Top-left messages【[VERA] ChatBoxTopLeft】(see in-match-chat-box.md)
│   │   ├─ Interface (single player) → radar, health bars, timers and Edit Layout
│   │   ├─ Mouse (single player, Controls on Android) → scrolling, orders, beacons, wheel zoom and queues
│   │   └─ Back → Game Controls from a settings tab, then the pause menu
│   ├─ Load / Save / Delete Game (single player only): save list, save name, confirmation
│   ├─ Abort Mission → Leave / Restart (campaign) or Observe (network) / Resume Mission
│   │      In a WOL tournament this is Surrender instead: OK / Cancel
│   ├─ Pause All Players / Resume All Players (relay matches only)
│   └─ Resume Mission (shows "Return to Game" with shared pause)
├─ Diplomacy (sidebar Diplomacy tab or Tab): Allies and Chat checkboxes per player;
│     Taunts On【[MultiPlayer] LANTaunts / WOLTaunts】; Your base is played by (offline skirmish: You,
│     Easy AI, Medium AI, Brutal AI, VERA AI; this match only); Return
│   └─ In campaign and co-op the tab opens the Mission Briefing instead (Return only)
├─ Page dialog (U, WOL only)
├─ Reconnect / kick dialog (opens when a player stalls): propose removing a player, Quit Game
├─ Layout edit (Ctrl+Alt+E or Edit Layout on UI Options): drag interface parts, Save【veraui.ini】/ Reset; Esc cancels
├─ Command bar: Beacon, Planning Mode, hide/show
├─ Hotkeys that change a setting:
│   Ctrl+Alt+F Performance Stats, Alt+Enter Full Screen, Ctrl+Alt+L Lock Cursor, Ctrl+Alt+K Show String Keys,
│   Ctrl+Alt+H Convenience Help,
│   Ctrl+Alt+T superweapon building timers【[VERA] SuperweaponBuildingTimers; no Options control】,
│   Alt+A relation colours, Alt+T team colours; /pause and /resume in chat drive the shared pause
└─ Result screens
    ├─ Skirmish / multiplayer score, campaign score: Continue only
    ├─ Co-op campaign results: Continue / Quit, chat
    └─ Campaign defeat: replay? (Yes / No)
```

## 3. Legacy pages players cannot reach

These retail pages open only in the diagnostics capture mode (`native_shell_ui`), so they are left out of the lists above:

- WOL welcome page, legacy sign-in, My Information, Buddy List, locale page
- The legacy lobby's Clan, Tournament, News and Page buttons and channel list
- The retail LAN and online room pages
- The 8 retail WOL Options checkboxes other than Play Music

## 4. Known issues

Remove an item here once it is fixed.

**One setting, several entry points**

- Audio Options, Themes and WOL Sound Options share the three volume sliders.
- Scroll Rate, Target Lines, See Hidden Objects and Tooltips appear on both Game Controls and an Options page.
- In network matches, the Controls and Audio Options pages also open Keyboard and Themes.
- Full Screen, Performance Stats and Language are in both the front-end Esc menu and Options.
- Online matches have two Game Speed sliders that apply differently and have different ranges.

**One rule set, saved three times**

- Skirmish, LAN rooms and online rooms each keep their own Short Game, Crates, Credits and so on: in `[Skirmish]`, `[LAN]` and `[WonlinePref]`.
- **VERA20K Pathfinding** is on by default. Turn it off for original RA2/YR movement. Skirmish remembers the choice. Each LAN or custom online room starts on VERA20K and the host chooses for everyone. Retail games are unranked. Quick Match uses VERA20K.
- The room's own additions (country bans, bridges, allying, No Harvester Auto-Attack) and its Superweapon Limit, Terrain Deformation, Building Production Queue, Fix Original Gameplay Bugs, Unit Rebalance, Dropships and Computer Takeover are never saved when changed in the room.
- Room name, ranked game, lobby watching and max players reset when the game restarts.

**Changes not saved, or shown state out of date**

- Changes on the Themes page take effect immediately. The next full settings save writes them to VERA.INI.
- After Ctrl+Alt+L locks the cursor, the Options checkbox does not follow.
- The online lobby's Observe checkbox is saved only by WOL Options OK.
- Going from Options to Keyboard and back does not write earlier Options changes to the file.

**No effect, or developer features shown to players**

- Ares, Skip Intro, Original YR Style, HD Map Previews and Smooth Online Menus can be changed in a match but do nothing there.
- Performance Stats, Show String Keys and Skip Intro are developer-oriented but sit in player menus.
- The main menu's 4 hidden typed codes (PENGO, THETEAM, HIRES, TOGGLE) play a sound but have no effect.

**Inconsistent behaviour**

- The front-end Esc menu's Exit Game quits without confirmation; the main menu's Exit Game asks first.
- The in-game menu's title "Game Options" has the same name as the "Game Options" page in the Options column, which is a different page.
- Esc opens the in-game menu but never closes it; on the Keyboard page Esc silently drops unsaved key assignments.

**Missing or ineffective features**

- Quick Match has no preferences; the My Information page that set them is unreachable.
- Buddies can only be added from the player card; there is no buddy list page.
- Check for Updates always fails on Android.
- Skipping the intro movies, ending the credits and opening the Esc menu all need the Esc key, which a touch-only player may not have.
