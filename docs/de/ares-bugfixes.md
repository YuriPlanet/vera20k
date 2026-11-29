---
layout: default
title: "Optionale Ares-Gameplay-Bugfixes"
lang: de
---

# Optionale Ares-Gameplay-Bugfixes <a id="optional-ares-gameplay-bugfixes"></a>

[English](../ares-bugfixes.md) · [简体中文](../zh-CN/ares-bugfixes.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ares 3.0 korrigiert eine Reihe von Gamemd-Verhalten in `Misc/Bugfixes.cpp`, `Misc/Bugfixes.Safeguards.cpp`, `Misc/Bugfixes.Buffer.cpp` und `Misc/Bugfixes.Perf.cpp` sowie den Crate-Fix in `Misc/Savegame.cpp`; diese benötigen keine INI-Schlüssel. Jeder Build nimmt diese Korrekturen vor, wenn das Spiel Ares ([Ares](ares.md)) spielt; Andere Spiele behalten das ursprüngliche Verhalten bei, einschließlich Fehlern. Jeder Rust-Port befindet sich im Engine-Besitzer der eingehängten Gamemd-Funktion, hinter dem Ares-Schalter des Spiels (`rules::ares_switch`), mit der Ares.dll-Funktion und dem Gamemd-Hook daneben. Teil 2 (die Zeilen „Puffer“ und „Perf“ am Ende der Tabelle) enthält auch `sim::ares_bugfixes_buffer_tests` und `sim::combat::ares_cliff_tests`.

Die Buffer-Hooks lesen die Regeltyplisten über ParseList (`1005B340` und ihre Instanziierungen): den 0x800-Puffer, Komma-Tokens und **Find, nicht FindOrAllocate**, sodass ein Listenname, den keine Registrierung enthält, gelöscht wird und ihm kein Typ zugewiesen wird. Retail registriert seine Listennamen mit Ausnahme von WCLBOLT2 (damit der Weather Controller zwei Bolzen anzeigt) und die Systeme nur DamageParticleSystems-Namen (SmallGreySmokeSys). Spielpaarungen, die sich auf die Zuteilung verlassen haben, registrieren nun ihre Namen und die Oracle-Tests der ursprünglichen Zuteilungsreihenfolge laufen ohne Ares.

Fokussierte Tests: `sim::ares_bugfixes_tests`, plus Ares-Fälle in den Besitzertests: `techno_ai` (Luftziel), `capture_manager_tests` (Gebäudeschicksal), `unit_repair_seek_tests` (Reparaturschacht), `failed_yard_repack_tests` (erzwungener MCV-Put), `transport_unload` (Schütze), `temporal_tests` (Oberste Schicht), `tesla_charging_tests` (Einheitsladegerät), `lifecycle_tests` (Wellenwand), `burst` (Index beibehalten). Stock-Oracle-Tests, deren Zeilen einen behobenen Fehler codieren, nehmen die Ares-Erwartung an oder überspringen diese Zeilen, wenn Ares spielt: die Burst-Index-Oracles, `deploy_tests` (Unload Return), `recruit_oracle_tests` (Zeilen, deren quadrierte Abstände überlaufen), `genetic_converter_tests` (abgelehnte MakeInfantry-Zeilen) und das `pending_production_tests` des Clients.

Status: **portiert**; **Präsentation** (Zeichnungen, Sounds, UI-Text: nicht portiert, sofern nicht anders angegeben); **n/a** (Absturzschutz für einen Zustand, den VERA nicht erreichen kann, oder DLL/CRT/memory/logging/save plumbing); **äquivalent** (VERA verhält sich bereits in jedem Spiel wie Ares); **Rest** (Gameplay, aber sein Host ist nicht portiert); **Superwaffe** (an die Superwaffenkette übergeben).

| gamemd-Hook | Ares.dll | Was Ares verändert | Status |
| --- | --- | --- | --- |
| `0x413FA3` | `1005C2D0` | Der Typ `Cloakable=` eines Flugzeugs verleiht ihm seine Stealth-Fähigkeit | portiert: `cloak_disguise::type_seeds_stealth`; Bestand setzt keine Flugzeuge/Gebäude mehr |
| `0x414D36` | `1005C190` | Ein Flugzeug behält ein in der Luft befindliches Ziel (AircraftClass::AI hat es in jedem Frame abgelegt) | portiert: `techno_ai` Flugzeugbesuch |
| `0x418478`, `0x4186D7`, `0x418826`, `0x418935`, `0x418A44`, `0x418B40` | `1005C2F0`..`1005C390` | Mission_Attack überspringt den Zielzellen-Scatter (und den Zielruf), wenn der Schuss das Ziel tötet | Äquivalent: `aircraft_release` Streuung und Ziel überspringen ein fehlendes Ziel (nativ dereferenziert es) |
| `0x41D887` | `1005C3B0` | Luftangriff mit einer leeren `SovParaDropInf=` Liste | n/a: Crash Guard (liest Element 0 einer leeren Liste) |
| `0x4239F0` | `1005C410` | Eine springende Animation mit `DamageRadius<0`, ohne Sprengkopf oder Schaden 0 verursacht keinen Schaden | portiert: `anim_class::anim_bounce_contact` |
| `0x424B23` | `1005C3E0` | Eine MakeInfantry-Animation, deren Infanterist nicht platziert werden kann, endet und UnInits ihn | portiert: `anim_class::anim_make_infantry` |
| `0x441C21`, `0x7387D1` | `1005C4D0`, `1005D530` | `ShakeScreen=0` dividiert nicht mehr durch Null | n/a: Bildschirmzittern ist Präsentation; VERA teilt nichts |
| `0x441D25` | `1005C4C0` | DestroyAnims-Neuzuordnung | früher portiert (`destruction_effects`) |
| `0x442CE0` | `1005C4F0` | Der Typ `Cloakable=` eines Gebäudes setzt seine Tarnfähigkeit voraus | portiert mit `0x413FA3` |
| `0x4430E8` | `1005C470` | Protokollzeile mit Nullnamen löschen | n/a: Protokollierung |
| `0x449FF8` | `1005C5D0` | Ein neu gepackter MCV wird mit `IKnowWhatImDoing` angehoben; keine Rückerstattung bei Nichterfüllung | portiert: `world_spawn::finish_undeploy`; Rest: Das Konvertierungsende wird nicht auf einer noch nicht platzierten Einheit ausgeführt |
| `0x44A5F0` | `1005C550` | Verkaufsüberlebende: höchstens neun Neuauswahlen nach einem Ingenieur, dann keine (ursprüngliche Schleifen) | portiert: `crew_survival::spawn_sale_crew` |
| `0x44A8A2` | `1005C530` | Ein verkauftes Gebäude erinnert sich, dass seine Überlebenden draußen sind (NoSurvivor) | portiert: `production_sell::sell_stage_one` |
| `0x455E4C` | `1005CB50` | FindRepairBay fragt nur nach Marinebuchten der Einheit, die keine Flugzeugplattformen sind, und akzeptiert nur ROGER | portiert: `unit_repair_seek` |
| `0x4586D6` | `1005C510` | KillOccupants registriert den Mörder als Zerstörer der Insassen (Vanilla hat es vertauscht) | portiert: `passenger::garrison_eject::kill_building_occupants` bucht jeden Insassen als vom Angreifer getötet ([dormant-stock-rules.md](dormant-stock-rules.md#assaulters)) |
| `0x4692A2` | `1005C630` | Das zweite von Haus angegriffene Ereignis liest den Tag | erneut Äquivalent: Der Tag-Dispatcher liest das Tag erneut (`capture_manager`) |
| `0x4693B0` | `1005C650` | Der ElectricAssault-Schuss einer Einheit lädt auch ein überwältigbares Gebäude auf | portiert: `tesla_charging::electric_assault_detonation` |
| `0x469467` | `1005C600` | Zeitliche Verzerrungen eines Fußes in der Luft oder der obersten Schicht auch | portiert: `temporal::temporal_detonation` |
| `0x472198` | `1005C6C0` | Keine Verbindung zur Gedankenkontrolle zu einem Parasiten in der Schwebe | Präsentation |
| `0x47243F` | `1005C680` | Ein eingenommener Computer steht in der Warteschlange eines Gebäudes. Wache, kein Schicksalswurf | portiert: `capture_manager::decide_unit_fate` |
| `0x4748A0` | `1005CC40` | ReadPip ohne die Standard-als-Index-Verzerrung; Ganzzahlwerte | portiert: `IniSection::read_pip` (`rules/ini_value.rs`); eine negative ganze Zahl behält den aktuellen Frame |
| `0x4759D4` | `1005CD00` | WriteEdge mit einer Kante außerhalb des Bereichs | n/a: INI-Writer |
| `0x47F9A4` | `1005C6F0` | Wände in der Farbe ihres Besitzers gezeichnet | Präsentation |
| `0x483BF1`, `0x565215` | `1006ADE0`, `1006AEC0` | Ein geladener Speicher behält seine Crates: CellClass::Load löscht kein CRATE- oder WCRATE-Overlay mehr (179, 242) und der No-Init-Konstruktor von Map leert die Crate-Slots nicht mehr (#895374, `Misc/Savegame.cpp`) | portiert: `Simulation::restore_map_authority_after_user_load` überspringt `reset_crates_after_user_load` |
| `0x48A4F9` | `1005D070` | Ein negatives Schadenspaket wählt seine Explosion nach Stärke aus | portiert: `detonation_anim::select_with_context` |
| `0x4B5EB0`, `0x4B5F9E`, `0x4B619F` | `1005C8B0`, `1005C890`, `1005C870` | Rauch des Pod-Anhängers ohne Waffe abwerfen, Meldung durch Null teilen, keine Atmosphäreneintrittsanimation, wenn nicht aktiviert | Superwaffe: Der DropPod-Lokomotor (`0x004B5B70`, `0x004B6040`) hat noch keinen Port |
| `0x4C6DDB` | `1005CE40` | Ein ARCHIVE-Ereignis gibt kein Verkaufsobjekt ohne ein Archiv-Ereignis | portiert: `world_commands::execute_archive_event` |
| `0x4CA0E3` | `1005C960` | Abgebrochene Gebäudeproduktion löscht die Verweise in der Seitenleiste darauf | n/a: Wache mit baumelndem Zeiger; Die Platzierung von VERA enthält keinen Objektzeiger |
| `0x4CA437` | `1005C9A0` | FactoryClass::ComputeCRC überspringt ein Absturzprotokoll | n/a: Protokollierung |
| `0x4D5782` | `1005C9F0` | Approach_Target verfolgt kein passiv erfasstes Ziel | portiert: `foot_approach::approach_foot_target` |
| `0x4D9EE1` | `1005CA30` | Eine Einheit wird an der Dockkoordinate | des Depots verkauft portiert: `production::foot_can_be_sold` ([ares-reverse-engineering.md](ares-reverse-engineering.md)) |
| `0x4DB87E` | `1005CA50` | Der Parasit eines Fußes nimmt seinen neuen Standort ein | portiert: `ground_pose::foot_set_location` |
| `0x4FA2E0` | `1005CC10` | SetThreat lehnt einen negativen Index | ab portiert: `house_threat::HouseSpatialThreat::adjust` überspringt einen Kernel außerhalb seines Gitters, wenn Ares spielt, auch den Inline-Kernel des Rebuilds, der nativ über das Gitter hinaus schreibt |
| `0x5005CC`, `0x50067C`, `0x5007BE` | `1005CBD0`, `1005CB30`, `1005CBF0` | Die Infanterie-Produktionsanforderungsflagge fällt nicht mehr auf die Fahrzeugflagge | portiert (Präsentation): `app::sidebar_projection` Cameo-Vorhersage |
| `0x50928C` | `1005CC30` | Die leere Factory wird nicht gelöscht (defekter Destruktor) | n/a: Ares verrät die Fabrik; VERA löscht es ständig (kein sichtbarer Unterschied) |
| `0x51DF27` | `1005CD50` | Der Limbo eines Teleporters löscht die markierte Koordinate seiner Teleport-Lokomotive | portiert: `lifecycle::techno_limbo_with_context` |
| `0x51F716` | `1005CD20` | Das Entladen eines eingesetzten Mannes gibt nach der Wache 1 zurück statt 450 | portiert: `deploy::infantry_mission_unload` |
| `0x52070F` | `1005CDD0` | Ein getarnter Infanterist taucht auf, um nur in Reichweite zu schießen | portiert: `world_fire` Infanteriegehäuse 9 (kein Test: Feuerwegbefestigung) |
| `0x52BA78` | `1005D7F0` | Animierte ParaDrop-, Chronosphere-, IronCurtain-, Detonate-, BlueMove- und IvanBomb-Cursor | Präsentation (Cursor-Timing) |
| `0x52BB64`, `0x53029E`, `0x6BD7E3` | `1005C940`, `1005CE30`, `1005C950` | Basis-MIX-Dateien werden vor LANGMD.MIX und `ares.mix` nach den Erweiterungsarchiven vor den Mastern gemountet | portiert: `AssetManager::mount_base_mix_files` |
| `0x6BE9BD` | `1005D840` | Ares-Ressourcen | n/a: DLL/Ressourceninstallation |
| `0x531726`, `0x53173F` | `1005D130`, `1005D140` | Bildschirmpips werden geladen | Präsentation |
| `0x534F89`, `0x5C9A6E`, `0x5FDDA4`, `0x615BD3`, `0x6BB9DD`, `0x720A61`, `0x720C42`, `0x720DE8`, `0x720F37` | verschiedene | Protokollzeilen | n/a: Protokollierung |
| `0x547043` | `1005E270` | Schwerwiegender Fehler wegen einer fehlenden Tileset-Datei | n/a: Loader-Diagnose |
| `0x56017A`, `0x5601E3` | `1005CF10`, `1005CF00` | Auflösungsgrenzen für den Optionsdialog | Präsentation (Launcher-Benutzeroberfläche) |
| `0x56BC54` | `1005D4A0` | Bedrohungsindex `(130*Y)/4 + X/4 + 131` mit einer 512-Grenzen-Prüfung | portiert: `house_threat::HouseSpatialThreat::caller_index`, nur für Anrufer von `0x0056BC50` (Handy `0x00481884`, Fuß `0x004D8657`/`0x004D8664`, Hausumbau `0x005094BE`/`0x0050957C`); die Inline-Leser (`0x0056BCD0`, `0x00585F40`, die Hierarchie-Seeds) behalten den Bestandsindex, sodass ab jeder vierten Zeile eine Bedrohung von der Zelle entfernt landet, die sie lesen. Betrifft nur Computer-Bedrohungskarten |
| `0x5CB0B1` | `1005D020` | Leistungstimer von Null | n/a: CRT |
| `0x5F6515`, `0x5F6560` | `1005C1A0`, `1005C240` | Quadratische XY-Abstände in 64 Bit, geklemmt auf `INT_MAX` | portiert: `util::native_coord::squared_xy_distance` (Teamrekrutierung/Zentrum, Docksuche) |
| `0x5F698F` | `1005CE70` | GetCell überspringt eine Duplikatsuche | n/a: keine Verhaltensänderung |
| `0x5F77F0` | `1005CE80` | Pip-SHPs mit `delete` | freigegeben n/a: Speicher |
| `0x621B80` | `1005C720` | FillRect auf die Oberfläche zugeschnitten | Präsentation |
| `0x62A2F8` | `1005CF20` | Ein Parasit, dessen Opfer zwei Ebenen höher stirbt, fällt als Bombe vom Opfer ab | portiert: `parasite::parasite_pointer_expired` (kein Test: Parasitenbefestigung) |
| `0x62C2ED`, `0x62CDE8` | `1005CFE0`, `1005CFA0` | Gas- und Brandpartikel nennen ihren Techno-Besitzer und sein Haus als Angreifer | portiert: `particles::gas`, `particles::fire` (kein Test: nur Namensnennung) |
| `0x65D8FB`, `0x65EC4A` | `1005D170` | Verstärkungen (Aktionen 7, 80, 107) benötigen ein bestehendes Haus, kein besiegtes `Player@X` im Mehrspielermodus | portiert: `team_script_vm::reinforcements` (kein Test) |
| `0x671152` | `1005D040` | PrismSupportModifier | früher portiert (`ruleset`) |
| `0x69281E` | `1005C790` | Power-Toggle-Cursor-Aktion | portiert: `app::input::power_mode::admits` ([ares-commands.md](ares-commands.md)) |
| `0x699C1C` | `1005CA80` | Löscht die PKT-INI zwischen Dateien | n/a: Laderinstallation |
| `0x6B7D50` | `1005D0A0` | CountDockedSpawns zählt tote Knoten mit einem beendeten gestoppten Timer | Präsentation: Nur Pips, NoSpawnAlt und die digitale Anzeige lesen es |
| `0x6E20D8` | `1005D150` | DestroyAttached übergibt einen Empfänger, der überlebt, anstatt eine Schleife zu durchlaufen | portiert: `trigger_runtime` Aktion 32 (abgedeckt durch `destroy_attached_*` Tests) |
| `0x6F661D` | `1005D280` | Letzter Gesundheitspunkt rot für ein totes Gebäude | Präsentation |
| `0x6F7561` | `1005C450` | InRanges planarer Arm für einen Flugzeugschützen (Vanille getesteter Flugzeugtyp) | portiert: `in_range::direct_reaches` |
| `0x6FA2C7` | `1005D330` | Fahrer eines offenen Transporters, nicht hinter Tieren gezogen | Präsentation |
| `0x6FC339` | `1005D200` | Ein zeitlicher Schuss von einem Gunner OpenTopped-Transporter benötigt ein eigenes TemporalImUsing | portiert: `fire_error` T22 (kein Test: benötigt eine Fire-Query-Fixture) |
| `0x6FCA30` | `1005D2B0` | DecloakToFire: Ein Passagier eines getarnten Transportmittels antwortet CLOAKED | portiert: `fire_error` T48 (kein Test) |
| `0x6FCF53` | `1005D320` | Assign_Target(NULL) behält CurrentBurstIndex | bei portiert: `concrete_effects::represented_assign_target_admitted` |
| `0x700E47` | `1005D1C0` | Eine fallende oder sich nach innen bewegende Einheit kann nicht aufgestellt werden | portiert: `deploy::can_deploy_slash_unload` |
| `0x707A47` | `1005D2E0` | LastTarget wird bei Ablauf gelöscht | n/a: VERA behält kein LastTarget |
| `0x707B09` | `1005D300` | MindControlledBy wurde nach Ablauf des Controllers gelöscht | n/a: Wache mit baumelndem Zeiger; Die Freigabe des Capture-Managers löscht VERAs ID-Link |
| `0x70CBDA` | `1005D260` | Schäden an der Railgun-Linie benennen das Haus des Feuerwehrmanns | portiert: `railgun` (kein Test: Der Empfänger leitet es bereits vom Live-Schützen ab) |
| `0x7119D5`, `0x716D98`, `0x717823`, `0x717855` | `1005D350`, `1005D390`, `1005D3C0` | No-Init-Konstruktor und Palettenzeiger werden zurückgesetzt | n/a: Sanitärinstallationen speichern/laden |
| `0x715857` | `1005D380` | Palettenlimit | früher portiert (`ruleset`) |
| `0x71810D` | `1005D3E0` | Ein deaktivierter oder ausgeschalteter Teleporter verweigert Move_To | portiert: `teleport_movement::teleport_move_to` |
| `0x718871` | `1005D420` | Eine amphibische oder WaterBeach MovementZone schwimmt nach einem Chrono-Warp | portiert: `teleport_chrono::chrono_post_warp_validation` (kein Test: Chrono-Leuchte) |
| `0x71AA52` | `1005D470` | IsAlive wird vor dem UnInit | eines verzerrten Objekts gelöscht n/a: Crash Guard für einen Garnisonszeiger |
| `0x71AF2B` | `1005D460` | Unverzerrbare zeitliche Ziele | früher portiert (`temporal`) |
| `0x72920C` | `1005D500` | Ein Tunnelbauer ohne Ziel stoppt | portiert: `tunnel_process::tunnel_pre_dig_in` |
| `0x730DB0` | `1005CAF0` | Die Guard-Taste ordnet nur die eigenen steuerbaren Objekte des Spielers an | portiert: `world_commands::area_guard_key_command` (kein Test) |
| `0x730EE5` | `1005D110` | Die Stop-Taste überspringt Berserker-Objekte | portiert: `app::input::dispatch::stop_qualifies` (kein Test) |
| `0x737CE4` | `1005D5E0` | Ein Schiff in seiner Marinewerft erleidet Schaden | portiert: `world_receiver` über `production_spawn::unit_war_factory_contact` (kein Test) |
| `0x73D81E` | `1005D5B0` | Ein `Gunner=` Transporter behält seinen letzten Passagier (keinen mit Geschütztürmen) | portiert: `transport_unload` |
| `0x73F7DD` | `1005D550` | Nur die Latzhose eines verbündeten Gebäudes ist passierbar | portiert: `object_entry` |
| `0x7440BD` | `1005D610` | Eine entfernte Einheit verlässt ihren Panzerbunker | portiert: `lifecycle::techno_limbo_with_context` (kein Test) |
| `0x749088` | `1005C9C0` | UnitTracker-Zähler auf 512 | geklemmt n/a: Überlaufschutz eines Score-Zählers VERA verwendet | nicht
| `0x74A884` | `1005D640` | Voxel-Animationssprung: eigene Schadenskopie pro Objekt, nächstes zuerst lesen, überspringen | portiert: `voxel_anim_effects` |
| `0x75F46E` | `1005D7A0` | Wellen zerstören Mauern nur mit einem `Wall=yes` Sprengkopf | portiert: `Simulation::commit_logic_wave_damage_request` |
| `0x7BB445` | `1005D7D0` | Ellipsenzeichnung auf einem ausgefallenen Schloss | n/a: Oberflächeninstallation |
| `0x7272B5` | `1005E2B0` | Ein Auslöser, der ein unbekanntes Haus benennt, erhält keine | Äquivalent: `map::triggers` löst einen negativen Index in kein Haus | auf
| `0x41088D` | `1005E230` | Nachricht für eine Typ-ID mit mehr als 24 Zeichen | n/a: Diagnose |
| `0x42461D`, `0x42463A`, `0x48A507`, `0x6CF3CF`, `0x7077EE`, `0x71A922` | — | Ares 0.A-Hooks fehlen in der 3.0-DLL | n/a: nicht in Ares 3.0 |
| `0x44A03C`, `0x739956`, `0x519FF8` | — | 0.A-Hooks wurden in 3.0 | aus Bugfixes.cpp entfernt n/a hier: jetzt in `Ext/Techno/Hooks.cpp` und `Ext/Infantry/Hooks.Saboteur.cpp` |
| `0x66D55E` | `1005BB00` | Buf_General: Die `[General]` Paradrop-, AnimToInfantry-, Secret*-, HarvesterUnit-, BaseUnit-, PadAircraft-, Shipyard-, RepairBay-, WeatherCon*- und BridgeExplosions-Listen werden zuerst über ParseList gelesen: 0x800-Puffer, nur suchen (ein unbekannter Name wird gelöscht, nicht zugewiesen); `*ParaDropNum=` durch ParseList<int> (`1005B030`), wodurch ein Token gelöscht wird, das nicht konvertiert wird | portiert: `native_processing::allocate_general_references`, `ParadropList::read_counts`; Die ursprüngliche Lesung von DefaultMirageDisguises folgt weiterhin und ersetzt sie |
| `0x67062F`, `0x66FA13`, `0x66F7C0`, `0x66F589`, `0x66F34B`, `0x66DD13`, `0x66DB93` | `1005BA30`, `1005BDF0`, `1005BDB0`, `1005BE00`, `1005BDD0`, `1005BE10`, `1005BA40` | Überspringen Sie die ursprünglichen 0x80 FindOrAllocate-Lesevorgänge dieser Listen (Buf_PPA stellt PrerequisiteProcAlternate, Buf_RepairBay NoParachuteMaxFallRate wieder her) | portiert mit `0x66D55E` |
| `0x66BC71` | `1005BA50` | Buf_CombatDamage: Scorches..Scorches4 und SplashList bis ParseList | portiert: `native_processing` CombatDamage (ein Nur-Suchen-Scorches-Lesevorgang weist nichts zu; VERA hat keinen Scorches-Konsumenten) |
| `0x672B0E` | `1005B830` | Buf_AI: die zwanzig `[AI]` Gebäudelisten über ParseList, AIForcePredictionFudge über ParseList<int> | portiert: `allocate_ai_references`, `GeneralRules::ai_force_prediction_fudge` |
| `0x7125DF`, `0x713171`, `0x713C10` | `1005BF90`, `1005C020`, `1005C040` | TechnoType DamageParticleSystems, DestroyParticleSystems, Dock, DebrisMaximums, DebrisTypes, DebrisAnims über ParseList bei `0x7125DF`; die späteren Dock- und Partikelsystem-Lesungen übersprungen | portiert: `process_techno_base`, `ObjectType::debris_maximums` |
| `0x75D660`, `0x75DAE6` | `1005C080`, `1005C0E0` | WarheadType AnimList, DebrisMaximums, DebrisTypes über ParseList bei `0x75D660`; Die späteren Trümmer lauten übersprungen | portiert: `process_warhead_family`, `WarheadType::debris_maximums` |
| `0x772462` | `1005C0F0` | WeaponType `Anim=` durch ParseList | portiert: `process_weapon_family` |
| `0x511D16` | `1005BE70` | Länderveteranenlisten über ParseList | früher portiert (`process_house_family`) |
| `0x4750EC`, `0x475107` | `1005BED0`, `1005BEF0` | ReadHouseTypesList (Owner, RequiredHouses, ForbiddenHouses, SecretHouses) liest in den 0x800-Puffer | portiert: `object_type` Hauslisten; Rest: Phobos `SuperWeaponSidebar.*Houses` (gleicher Leser) behält 0x80 in einem `phobos` Build, wenn das Spiel Ares | spielt
| `0x47527C`, `0x475297` | `1005BED0`, `1005BEF0` | GetAlliesBitfield-Puffer | früher portiert (`read_houses_list`) |
| `0x7274AF`, `0x7274C8`, `0x727529`, `0x727544` | `1005BED0`, `1005BEF0`, `1005C070` | `[Events]`/`[Actions]` Zeilen auslösen, die in den 0x800-Puffer gelesen werden | n/a: Der INI-Loader (`0x00525A60`) behält 511 Bytes einer Zeile, daher füllt ein Wert niemals den ursprünglichen 512-Byte-Puffer |
| `0x6A9348` | `1005BF00` | Cameo-Tooltip formatiert mit `_TRUNCATE` | n/a: Pufferschutz; VERA erstellt den Tooltip als String |
| `0x70CAD8` | `1005BF80` | Eine Railgun-Linie, die auf den Boden trifft, rollt dort nicht mehr über den zerstörbaren Klippeneinsturz | portiert: `railgun::line_damage` |
| `0x489562` | `1005BE20` | DamageArea rollt die zerstörbare Klippe der Einschlagzelle (RandomRanged(0,99) < CollapseChance), nach den Luftempfängern und vor dem Spread Walk | portiert: `world_receiver::collect_area` |
| `0x48A634`, `0x5FF86E`, `0x422FCC`, `0x550BCA`, `0x62CEC9`, `0x6D7847`, `0x420F40` | `1005E090`, `1005E190`, `1005E020`, `1005E0B0`, `1005E170`, `1005E1B0`, `1005E000` | Detaileffekte (Gefechtskopfblitz, Scheinwerfer, Animationen, Laser, Partikel, Pixelfunkeln, Alphaformen) bleiben eingeschaltet, solange die Bildrate dem Ziel der Spielgeschwindigkeit entspricht (`RulesExt::DetailsCurrentlyEnabled` `1002A6C0`: `fps >= 60/clamp(GameSpeed,1,6)` bevor die Regelhysterese abgefragt wird) | Präsentation: nicht portiert; `app::presentation::detail::DetailState` hat keinen Spielgeschwindigkeitseingang |
| `0x551A30` | `1005E0D0` | Der einzelne benachbarte Y-Sortierdurchlauf der Bodenebene wird zu einem vollständigen `std::sort` von einem Fünfzehntel der Ebene pro Frame (`CurrentFrame % 15`, eine Viertelblock-Überlappung, das letzte Fenster bis zum Ende) | n/a: VERAs Simulation hält Ground ungeordnet und sein Bild sortiert die gesamte Ebene in jedem Frame (`Simulation::ground_draw_order`), was dieser Fix angeht |
| `0x5F6612` | `1005E140` | UnInit gibt den Ablauf des Objekts nur bekannt, wenn Limbo fehlschlägt; Eine erfolgreiche Limbo-eigene Destroy(1)-Sendung ist die einzige | Rest: VERA behält beide Sendungen und deren Befehl um Limbos Schritte bei; Ein Unterschied zeigt sich nur dort, wo ein Hörer die Wiedergabe oder die frühere Sendung unterschiedlich behandelt (der Dead-Building-Animationsslot); separater Lebenszyklusmechanismus |
| `0x725A1F` | `1005E040` | Der Ablauf einer `[General] Behind=` Animation wird den Animationshörern nicht mitgeteilt | n/a: Nur sein Besitzer besitzt eine Behind-Animation und der Besitzer lässt sie fallen, bevor er sie zerstört (`techno_ai` Behind-Indikator) |
| `0x6F90F8`, `0x707EEA`, `0x70133E`, `0x458E1E` | `1005E210`, `1005E1D0`, `1005E1F0`, `1005E070` | `max`/`min` Makros rufen GetWeaponRange / GetFoundationWidth nicht mehr zweimal auf | n/a: die gleichen Ergebnisse (`70133E`s zweiter Passagierscan berechnet das gleiche Minimum) |
