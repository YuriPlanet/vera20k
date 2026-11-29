---
layout: default
title: "Ares Kampf- und Simulationshaken"
lang: de
---

# Ares Kampf- und Simulationshaken <a id="ares-combat-and-simulation-hooks"></a>

[English](../ares-combat-sim-hooks.md) · [简体中文](../zh-CN/ares-combat-sim-hooks.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Dies sind die Ares 3.0-Kampf-, Simulations- und INI-Hooks des Hook-Passes 2026-11-08, die keine frühere Kette zitiert hatte; Jeder Build benötigt sie, wenn das Spiel Ares spielt ([Ares](ares.md)). Jede Zeile gibt den Gamemd-Hook, die Ares.dll-Funktion und was VERA20K damit macht: portiert (der Rust nennt beide Adressen neben dem Code), äquivalent (die Engine verhält sich bereits wie der Hook), nicht anwendbar oder Rest (mit dem Grund, warum er übrig bleibt).

## Portiert <a id="ported"></a>

| Haken | Ares.dll | Name | Wo |
|---|---|---|---|
| `0x4895B8` | `100531F0` | DamageArea_CellSpread1 | `sim::combat::cell_spread::area_damage_cells` |
| `0x4895C7` | `10053250` | DamageArea_CellSpread2 | gleich |
| `0x4899BE` | `10053270` | DamageArea_CellSpread3 | gleich |
| `0x4456E5` | `10053D80` | BuildingClass_UpdateConstructionOptions_ExcludeDisabled | `sim::production::production_tech` |
| `0x6FD438` | `100563A0` | TechnoClass_FireLaser | `sim::combat::laser::create` |
| `0x7187DA` | `10037BC0` | TeleportLocomotionClass_Unwarp_PreventSelfCrush | `sim::movement::teleport_chrono` |
| `0x7188F2` | `10037BE0` | TeleportLocomotionClass_Unwarp_SinkJumpJets | gleich |
| `0x446AAF` | `10036860` | BuildingClass_Place_SkipFreeUnits | `sim::building_art` (Grand_Opening) |
| `0x4444E2` | `100415E0` | BuildingClass_KickOutUnit_FindAlternateKickout | `sim::production::production_queue` |
| `0x65DBB3` | `1003A340` | TeamTypeClass_CreateInstance_Plane | `sim::team_script_vm::reinforcements` |
| `0x469EBA` | `1001A090` | BulletClass_DetonateAt_Splits | `sim::combat::airburst` (`ares_emit`) |
| `0x468EB9` | `1001A7E0` | BulletClass_Fire_SplitsA | `ProjectileType::airburst_arm` (Fallleiter) |
| `0x468FFA` | `1001A810` | BulletClass_Fire_SplitsB | dasselbe (`world_receiver` Cluster-Gate) |
| `0x5D7163` | `1001F220` | MPGameMode_SpawnStartingUnits_Types | `sim::scenario_bootstrap::starting_unit_candidates_for_country` |
| `0x5D7337` | `1001F200` | MPGameMode_SpawnStartingUnits_NoInfantry | `sim::scenario_bootstrap` (Starteinheitsschleife) |
| `0x5D6D9A` | `1001EE10` | MPGameModeClass_CreateStartingUnits_UnitCost | `sim::scenario_bootstrap::starting_unit_budget` |
| `0x417E16` | `1004C8B0` | AircraftClass_GetActionOnObject_Dock | `Simulation::entry_click_action` (Flugzeugarm) |
| `0x4CDE64` | `1004D930` | FlyLocomotionClass_sub_4CD600_HunterSeeker_Ascent | `sim::movement::fly_height::FlyRuntime::step_height` |
| `0x4CDF54` | `1004DA20` | FlyLocomotionClass_sub_4CD600_HunterSeeker_Descent | gleich |
| `0x4CE85A` | `1004D8A0` | FlyLocomotionClass_UpdateLanding | `sim::world::fly_landing` (`ares_hunter_seeker_reacquire`) |
| `0x4CCB84` | `1004D7A0` | FlyLocomotionClass_ILocomotion_Process_HunterSeeker | `sim::hunter_seeker` (`ares_hunter_seeker_process`, von `fly_process`) |
| `0x4CD9C8` | `1004DA90` | FlyLocomotionClass_sub_4CD600_HunterSeeker_UpdateTarget | `sim::hunter_seeker` (`ares_hunter_seeker_update_target`) |
| `0x4CF3D0` | `1004DC30` | FlyLocomotionClass_sub_4CEFB0_HunterSeeker | `sim::hunter_seeker` (`ares_hunter_seeker_height`, `_detonate`) |
| `0x4D8D95` | `1004E050` | FootClass_UpdatePosition_HunterSeeker | `sim::movement::per_cell` (`ares_hunter_seeker_parting_strike`) |
| `0x5D7048` | `1001F0B0` | MPGameMode_SpawnBaseUnit_BuildConst | `sim::scenario_bootstrap::ares_place_starting_construction_yard` |
| `0x5D6F61` | `1001ED60` | MPGameModeClass_CreateStartingUnits_BaseCenter | `sim::scenario_bootstrap::ares_settle_starting_construction_yards` |
| `0x5F4FF9` | `1004F470` | ObjectClass_Put_IsFlammable | `TerrainObjectState::joins_logic_on_unlimbo` |
| `0x71B99E` | `1004F4E0` | TerrainClass_ReceiveDamage_ForestFire | `sim::combat::world_receiver::commit_terrain` |
| `0x71C5D2` | `1004F4B0` | TerrainClass_Ignite_IsFlammable | `sim::terrain_fire` (`terrain_catch_fire`) |
| `0x71C7C2` | `1004F530` | TerrainClass_Update_ForestFire | `sim::terrain_fire` (`ares_spread_forest_fire`, von `terrain_spawn`) |
| `0x6FF5F5` | `10056E60` | TechnoClass_Fire_OtherWaves (Laserarm) | `sim::combat::world_fire` (FireAt tail); die Wellentypen in `sim::wave` |
| `0x75FA29` | `10057080` | WaveClass_Draw_Colors | `app::presentation::fire_effects::ares_wave_blend`, jetzt auch für Laser |
| `0x760BC2` | `10057000` | WaveClass_Draw2 | `render::terrain_surface_lines` (ein Laserpixel im Modus 11) |
| `0x760DE2` | `10057040` | WaveClass_Draw3 | gleich |
| `0x7609E3` | `10057120` | WaveClass_Draw_NodLaser_Details | `app::presentation::fire_effects::build_weapon_wave_draws` (jeder Laser ist gezeichnet) |
| `0x686D7F` | `1002F680` | INIClass_ReadScenario_CacheSP | `CampaignLoadingMetadata::load_text_color` (MISSIONMD `LoadScreenText.Color`, standardmäßig mit dem Präfix `SOV`/`YUR`/`TUT` des Dateinamens); Ohne MISSIONMD behält die Statik die Farbe eines früheren Szenarios in Ares, die Standardfarbe in VERA |
| `0x642B36` | `1002F870` | ProgressScreenClass_GetLoadTextColor | `app::loading::pump`: Der Kampagnentitel und das Briefing orientieren sich an diesem Schema, sofern es existiert |
| `0x642B91` | `1002F870` | ProgressScreenClass_GetSideColor | `NativeLoadingScreenState::resolve_player_colors`: das `LoadScreenText.Color` des Landes (frühes Lesen von `0x6847B7`) nach dem Beobachter-LightGrey-Test |
| `0x715320` | `10041DC0` | TechnoTypeClass_LoadFromINI_EarlyReader | `WaterImage=`, einlesen `rules::native_processing::pass_techno`; seine VXL- und SHP-Zeichnungen sind in `app::presentation::instances` (`0x73B4A0`, `0x73C5FC`) |

- Flächenschaden geht durch Ares' `CellSpreadEnumerator` über das Standardband `ftol(CellSpread + 0.99)`, begrenzt auf 0x100. Für die Bänder 1..10 sind die Zellen die Bestandstabellen mit `(-1,-1)`, die vor `(1,-1)` besucht wurden; Band 11 verliert das wiederholte `(-3,11)` der Aktientabelle; Eine negative Band bringt nichts.
- `LaserThickness=` (WeaponTypeExt `+0x64`, -1) wird gelesen. SpawnLaser nimmt es über 1. Der Ares-Arm von FireAt (`100563D0`, Haken `0x6FF4DE`) legt jetzt jede Breite fest: Der Strahl eines Gebäudes hat die Dicke oder 3 (ein unterstützter Prisma-Turm fügt dann seine Intensität hinzu), jeder andere Feuerstrahl hat die Dicke (unterstützt über 3) oder 2, unabhängig von seiner Farbe. Der Prisma-Stützbalken (`10016490`) hat eine nicht negative Dicke.
- Die freien Einheiten eines Gebäudes (`FreeUnit=`) kommen nur vom ersten Ort, der den Block erreicht, sodass ein Gebäude, das Ares‘ ChronoWarp entfernt und wieder einsetzt, keinen zweiten Harvester liefert. Das Flag ist BuildingExt `+0xC`, gespeichert und gehasht.
- Eine geschäftige Fabrik übergibt ihr Produkt an ein anderes Gebäude mit den Herstellern `Factory=` und `Naval=`, deren Typ das Produkt `CanBeBuiltAt` (`1003D9A0`, jetzt ein Helfer bei der Verwendung durch FindFactory) ist, statt nur desselben Typs.
- Der Träger eines Droppod-Teams ist der `GetParadropPlane` (`1001BCB0`: Country, dann Side `ParaDrop.Aircraft=`, dann PDPLANE) des Hauptbesitzers, derselbe Helfer, den die ParaDrop-Superwaffe verwendet.
- TS-Laserwellen: Eine Waffe hinter FireAts Laser, Bolzen und beiden Strahlungsarmen und ohne `IsMagBeam=` erstellt über CreateWave eine WaveClass vom Typ 2 für `Wave.IsBigLaser=` oder vom Typ 1 für `Wave.IsLaser=` (WeaponTypeExt `+0x3A`/`+0x39`), selbst wenn der Schütze bereits eine Welle verknüpft; Die neue Welle nimmt den Link. Draw_NonMagnetic (`0x761640`) des Konstruktors verschiebt beide Endpunkte um 5 % aneinander vorbei (binary32 1.05, nein +50 Z) und übernimmt die Ecken des Typs (Laser 34 längs und 44 quer, BigLaser 27 und 34); Der Laser startet vollständig gezeichnet (dFront 1.0, nLaserIntensity 160) und seine einzige Update_Wave zeichnet unter den Ares-Bereichs- und Umkehrregeln die Zellen auf. WaveClass_Update (`100571A0`) aktualisiert nie wieder einen Laser: Bei jedem Frame trifft sein AmbientDamage auf diese Zellen, dann sinkt die Intensität um 6 und die Welle bleibt unter 32, sodass sie bei 22 Frames Schaden anrichtet. Der Client füllt sein Sechs-Punkte-Polygon und hellt Rot und Blau um die Intensität auf (Draw_Laser `0x7609E0`, ModifyWaveColor mit den Farben der Waffe in Ares).
- Airburst und Splits: BulletTypeExt `Splits`, `RetargetSelf`, `RetargetAccuracy`, `AirburstSpread` und `AroundTarget` (`+0x1C`..`+0x30`) werden gelesen und `Airburst= or Splits=` übernimmt die Airburst-Arme der Einschlagleiter. Der Schwanz schickt ein `CreateBullet` Kind (Schaden, Sprengkopf, Geschwindigkeit, `Bright=`, `ProjectileRange=`) zu jeder Kartenzelle innerhalb von `AirburstSpread=` der Explosion (die 9 um ihn herum bei der Standardeinstellung von 1,5; das einzige `Airburst=` Projektil im Einzelhandel, `[V3AirburstP]`, wird von keiner Waffe abgefeuert) oder mit `Splits=` `Cluster=` Kinder in nahegelegenen Technos (CanAffectHouse, unter 1280 Leptonen, `AA=` für Flugzeuge) und zufällige Zellen, neu ausgerichtet durch `RetargetAccuracy=`. Jedes Kind zeichnet ein Szenario `RandomRanged(0, 31)` für seinen Drop-Vektor (`launch::ares_airburst_launch_velocity`, die Sinustabelle des Spiels, wie YRpp `Math::sin` sie nennt).
- `StartInMultiplayer.Types` (CountryExt `+0x1C0`, NullableVector über TechnoTypeClass::Find, vor `.WithConst` lesen, nicht vererbt): Eine festgelegte Liste des eigenen Landes des Hauses enthält seine Starteinheitenkandidaten in Listenreihenfolge, nur Einheiten- und Infanterietypen, ohne AllowedToStartInMultiplayer-, Besitzer-, Tech-Level- oder BaseUnit-Filter. Eine Liste nur anderer Typen ist die Standard-Beide-Leer-Ablehnung (`0x5D72AB`); Eine Liste, die zu nichts aufgelöst wurde, gibt Erfolg zurück (`0x5D743E`), sodass das Haus nichts hervorbringt und ihm das gesamte Budget gutgeschrieben wird. Ohne Infanteriekandidaten zieht ein Haus immer ein Fahrzeug. Das unbepreiste Budget bildet den Durchschnitt der gelisteten Einheiten-/Infanterietypen der nicht-passiven Länder plus die AllowedToStartInMultiplayer-Typen innerhalb der Technologiestufe des Spiels, die die nicht gelisteten besitzen, BaseUnit gelöscht, in vorzeichenloser Arithmetik.
- Die Flugzeugdepotreihe lässt das `UnitRepair=` Gate fallen: Das Flugzeug eines menschlichen Spielers über einem Gebäude, dessen `Dock=` Antworten auflistet. Geben Sie ein, wenn das Gebäude einen freien oder eigenen Kontaktplatz hat, keinen ersten Passagier (`+0x118`, TechnoClass `Passengers.FirstPassenger`, wie `BuildingClass::Receive_Radio 0x43C2D0` es eingibt) und sein CAN_LOAD ROGER ist, sonst NoEnter; Jedes andere Gebäude behält die Auswahl. Ein Harrier gibt jetzt mit einem Klick sein eigenes Luftwaffenkommando ein.
- Eine `HunterSeeker=` Fliege steigt beim Start bei `HunterSeeker.EmergeSpeed` und ansonsten bei `.AscentSpeed` und (wenn es sich nicht um ein Landungsschiff handelt) sinkt bei `.DescentSpeed`, jeweils begrenzt durch die verbleibende Distanz und fällt auf die Werte von `[General]` zurück. Es landet nie: Sein Lande-Callback erfasst ein Ziel, wenn es keins hat, und stoppt bei Erfolg die Landung, klettert zurück auf die Flugebene des Typs, hebt die Verbindung zum ersten Kontakt auf und greift an.
- Ein Chrono-Warper unter dem Eisernen Vorhang zerquetscht sich nicht mehr an seiner Landezelle. Auf einem Wasserfeld schwimmt eine Einheit, die wegen Strommangels offline ist, nicht und eine `SpeedType=Hover` `JumpJet=` Einheit sinkt ohne den Eintrittstest (`0x718A66`).

## Äquivalent <a id="equivalent"></a>

| Haken | Ares.dll | Name | Grund |
|---|---|---|---|
| `0x70CEA0` | `10054310` | TechnoClass_EvalThreatRating_Verses1 | Die Bedrohungsbewertung lautet `WarheadType::interaction`, die Ares-Verse-Tabelle (`sim::combat::greatest_threat`) |
| `0x70CF45` | `100542E0` | TechnoClass_EvalThreatRating | gleich |
| `0x76110B` | `10057180` | WaveClass_RecalculateAffectedCells_Clear | Ares setzt die Zählung auf Null, anstatt sie freizugeben; `Vec::clear` (`sim::wave`) |
| `0x483226` | `1005F970` | CellClass_CrateBeingCollected_Firepower2 | portiert mit den Crate-Multiplikatoren (`sim::crates::effects`); Das Speichern der Größe in einem 1,0-Slot ist das Lagerprodukt |
| `0x523932` | `10041890` | InfantryTypeClass_CTOR_Initialize | setzt die Klangfelder der Sequenz auf Null, die der Standardkonstruktor nicht gesetzt hat; Rust-Sequenzen beginnen auf Null |
| `0x72FA1A` | `1002FA50` | Sides_MixFileYuriFiles1 | `Sidebar.YuriFileNames` wählt RADARY/BKGD*Y in `render::sidebar_chrome` (`SidebarArtNames::for_yuri`, mit Geschwistern `1002FA60`/`1002FA70`) |
| `0x6FFF9E` | `10056D70` | TechnoClass_GetActionOnObject_IvanBombsB | überspringt die Selbstdetonationssprosse des Stocks; `Simulation::bomb_detonate_action` beantwortet stattdessen das Ares-Prädikat |
| `0x643BB9` | `1002F890` | ProgressScreenClass_UpdateSingleProgressBar | Die Kampagnenzählerzeile zeigt kein Farbschema: DrawFill `0x643400` zeichnet durch die SPLDBR-Konvertierung bei `+0x74`, `+0x71` zeichnet keinen Umriss im Modus 0 und die Beschriftung ist leer (`app::loading::pump::render`) |
| `0x55403D` | `1002F850` | LoadProgressMgr_Draw_SkipShadowOnNullString3 | Die Ladetextzeichnung fügt ihren Hintergrund in jedem Build nur hinter angelegten Glyphen hinzu (`app::loading::pump::render`); stock mischt eine Box unter einem leeren `GUI:LoadingEx` |

## Nicht zutreffend <a id="not-applicable"></a>

| Haken | Ares.dll | Name | Grund |
|---|---|---|---|
| `0x5BE974` | `100079D0` | MouseClass_GetCursorFirstFrame | die Tabellenleser bedienen nur `Tactical::DrawWaypointPaths`, dessen YR-Pfade immer leer sind (`render::cursor_atlas`) |
| `0x5BE994` | `10007A50` | MouseClass_GetCursorFrameCount | gleich |
| `0x4F8F54` | `1002F610` | HouseClass_Update_SlaveMinerCheck | in 3.0 nicht erreichbar: HasBeenDefeated (`10024990`, Hook `0x4F8EBD`) kehrt immer zu `0x4F8F87` zurück, daran vorbei |
| `0x474DEE` | `10067700` | INIClass_GetFoundation | Debug-Protokoll nur eines ungültigen Werts |
| `0x474E8E` | `10067740` | INIClass_GetMovementZone | gleich |
| `0x477007` | `10067760` | INIClass_GetSpeedType | gleich |

## Rest <a id="residual"></a>

| Haken | Ares.dll | Name | Grund |
|---|---|---|---|
| `0x5227A3` | `1002F9C0` | Seiten_Verkleidung | der PermaDisguise-Arm von `InfantryClass::ClearDisguise` (`0x522780`) hat keinen Rust-Anrufer (die Schadensanzeige lässt nur Nicht-PermaDisguise-Typen zu); der Konstruktionsarm `0x6F422F` der gleichen Funktion wird portiert |
| `0x4016F0` | `1005AF20` | IDXContainer_LoadSample | Ares lose WAV-Samples und zusätzliche Audio-Taschen (`Misc/Audio.cpp`); Das Client-Audio hat weder |

Hinweise zu den im Folgepass 2026-11-08 portierten Mechanismen:
- `.WithConst`: Der Hof ist das erste `[AI] BuildConst=` Gebäude, das das Haus voraussichtlich bauen wird; Es wird konstruiert, ForceMission(Guard)ed (Assign_Mission, vt+0x1F0), BaseSpawnCell bewegt sich eine Zelle nach links für ein Fundament über 2, und ein Computerhaus führt die KI-Einsatzhälfte eines Yard aus, jetzt ein Helfer (`Simulation::refresh_ai_base_after_deploy`, `0x00505180` plus Knoten Null, BasePlan-Mitte und die drei Latches), die mit `deploy_mcv` in seiner Basiszelle geteilt werden. Durch die Lagerplatzierung wird der Hof dann an dieser Zelle platziert, andernfalls in deren Nähe. BaseCenter, dann QueueMission(Construction, 1)s und im Platzierungsbereich Enter_Idle_Mode(0, 1)s für jeden ConYard des Hauses, Basen ein- oder ausschalten. Verfolgter Aufbau: Der Hof öffnet sich während seines Unlimbo, davor stellt Unlimbos eigener Enter_Idle_Mode(1, 1) den Bau in die Warteschlange. Ein Mensch öffnet sich an seiner Zellenposition: Mark (`0x0043F180`) erreicht CellClass::AddContent, dessen DiscoveredBy(PlayerPtr) (`0x0047E9DC`) außerhalb einer Kampagne läuft, und Building DiscoveredBy (`0x0044D5D0`) lässt ein Menschengebäude mit dem erzwungenen Guard-Strom und nichts in der Warteschlange zu. Ein Computer öffnet sich bei der Entdeckung seines Besitzers (`0x00440E76`), seine aktuelle Mission ist die erzwungene Wache. Beim Öffnen wird das Bereitschaftsbyte (`+0x6DD`) gesetzt; Die QueueMission von BaseCenter beginnt mit der Konstruktion, die Mission_Construction des ersten Updates startet den Aufbau neu und das übrig gebliebene Bereitschaftsbyte ermöglicht es der zweiten Bereitschaftsprüfung des Updates (`0x0043FF91`), den in der Warteschlange befindlichen Guard zu starten, sodass der Abschlussstatus von Mission_Construction nie ausgeführt wird. Eine frühere Lesung ließ den Hof eines Menschen verschlossen; Der Test wurde mit Kampagnenerkennungsregeln durchgeführt.
- Geländebrand: IsOnFire (`+0xCC`) auf `TerrainObjectState`, gespeichert und gehasht, wenn es eingestellt ist. Der Baum besitzt seine Feueranimationen (`AnimObject::owner_terrain`, die absolut gespeichert sind, da sich ein Baum nie bewegt); Der letzte Rückruf von SetOwnerObject ist Finish_Fire_Death, der Ablauf des Zeigers trennt sie und der tödliche Arm löscht ihre Schleifen (ClearLoopsForOwner `0x00422B80`). `Sparky=` (WarheadTypeClass+0x14A), `TreeFire=` und `TreeFlammability=` (Rules+0x588, Konstruktor 0.1) werden gelesen. Reste: Finish_Fire_Deaths Zerfall eines Null-Gesundheitsbaums ist unerreichbar (ein tödlicher Treffer zerstört den Baum im selben Aufruf); Die Ausbreitung erfolgt nach dem gesamten Bühnenschritt und nicht direkt nach der IsAnimated-Zeichnung, was sich nur bei einem animierten brennbaren Nicht-Spawner-Baum unterscheidet, der in diesem Frame seinen Mittelpunkt erreicht. Ein fehlender `TreeFire=`-Eintrag erstellt keine Animation, wenn native Indizes nicht aktiviert sind.
- Bestandsbefund: Wenn ein Haus keine Art von Starteinheitenkandidaten hat, gibt Gamemds `GenerateStartingUnits` (`0x5D70F0`) false zurück und sein Aufrufer `Generate_Starting_Units` (`0x5D6D80`, der vt+0xCC-Aufruf nach `0x5D6F77`) kehrt sofort zurück, sodass spätere Häuser weder Einheiten noch Credits erhalten; VERA überspringt nur dieses Haus.

## Tests <a id="tests"></a>

`StartInMultiplayer.WithConst` hat `ares_start_with_const_places_a_construction_yard_for_the_base_unit` (`sim::scenario_bootstrap`); das Geländefeuer `ares_a_sparky_hit_sets_a_flammable_tree_alight_until_its_fire_anim_ends` und `ares_a_burning_tree_spreads_to_its_flammable_neighbours` (`sim::terrain_fire`); der HunterSeeker-Schritt `ares_hunter_seeker_detonates_and_descends_inside_its_proximities` (`sim::hunter_seeker`). `StartInMultiplayer.Types` hat `ares_start_in_multiplayer_types_replace_the_starting_candidates` und `ares_start_in_multiplayer_types_enter_the_unit_cost_average` (`sim::scenario_bootstrap`); die Dock-Reihe `ares_a_harrier_enters_its_listed_dock_and_keeps_select_elsewhere` (`sim::world::passenger_entry_tests`, Einzelhandel), die den Stock-Einzelhandelscheck ersetzt, bei dem ein Jet über dem Servicedepot mit NoEnter antwortet; der HunterSeeker-Flug `ares_hunter_seeker_climbs_and_descends_at_its_speeds` (`sim::movement::fly_height`) und `ares_hunter_seeker_skips_the_landing_callback` (`sim::world::fly_landing`).

Die Laserwellen haben `ares_laser_wave_damages_its_cells_on_each_update_until_it_fades` (`sim::world::world_tests`, Einzelhandel) und `laser_wave_constructor_extends_its_beam_and_takes_its_type_size` (`sim::wave`).

Der Ares Airburst hat `ares_airburst_sends_one_child_to_each_cell_within_the_spread` und `ares_splits_send_cluster_children_to_nearby_technos_or_random_cells` (`sim::combat::airburst`) und ersetzt damit die alte Prüfung, dass Ares kein Heck hat. Ares ersetzt zwei standardmäßige native Vergleiche: Das Band-11-Cell-Spread-Oracle und die Busy-Factory-Redirect-Zeilen laufen nur ohne Ares, und das Laser-Birth-Korpus überspringt seine Breiten- und Unterstützungsprüfungen unter Ares. Neben dem Ares-Verhalten gibt es eigene Tests (`ares_area_damage_walks_the_cell_spread_enumerator_ring_order`, `ares_busy_factory_exit_takes_another_type_that_can_build_the_product`, `ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths`).

