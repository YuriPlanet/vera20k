---
layout: default
title: "Optionale Ares-Tor-, Mauer-, Graben-, Tunnel- und Fundamenthaken"
lang: de
---

# Optionale Ares-Tor-, Mauer-, Graben-, Tunnel- und Fundamenthaken <a id="optional-ares-gate-wall-trench-tunnel-and-foundation-hooks"></a>

[English](../ares-building-hooks.md) · [简体中文](../zh-CN/ares-building-hooks.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build benötigt diese Hooks, wenn das Spiel Ares ([Ares](ares.md)) spielt; Andere Spiele behalten alle unten genannten Aktienpfade bei. Diese Seite deckt die Hooks von `Ext/Building/Hooks.Gates.cpp`, `Hooks.Infiltrate.cpp` (die Seitenleiste und AllyWith-Ones), `Hooks.Sensor.cpp` (das Neuzeichnen), `Hooks.Trenches.cpp`, `Hooks.Tunnels.cpp` und `Ext/BuildingType/Hooks.cpp` (Pips, Outline, Undeploy) ab, die auf keiner anderen Seite zitiert wurden. Die Tabelle am Ende gibt die Disposition jedes Einzelnen wieder.

```ini
[SANDTRCH]                ; BuildingType
IsTrench=Sand             ; a trench kind (case-sensitive name); placement
GuardRange=4              ;   links it to a trench of the same kind

[TunnelTypes]
0=Subway                  ; each value names a tunnel type (any case)

[Subway]
Passengers=8              ; each House's network holds this many (-1: any)
MaxSize=0                 ; read, used by nothing in 3.0

[GATUNNEL]                ; BuildingType
Tunnel=Subway             ; an entrance of the Subway network
SizeLimit=15              ; the largest Size= that may enter
```

## Was es bewirkt <a id="what-it-does"></a>

- **Wände.** Die Any-Wall-Abfrage von `CellClass::IsWallConnectableInDirection` (`0x00480510` mit Typ -1) antwortet auf `Wall=` des OverlayType für jeden Index anstelle der Standard-GAWALL-, NAWALL- und GAFWLL-Literale (Ares `10015740`, Hook `0x480534`; `sim::cell_kernel::wall_connection_step`). Einzelhandelssandsäcke (GASAND), die zivilen Zäune (CAFNCB, CAFNCW, CAFNCP) und die Kremlmauer (CAKRMW) zählen jetzt: Ein `Wall=yes` Sprengkopf kann auf ein Ziel hinter ihnen schießen (`combat::line_of_fire`), eine gerade Kugel stoppt auf ihnen (`world::projectile_collision`) und ein Abpraller stoppt auf ihnen (`world::bounce_terrain`). Sparks behalten die Literale bei: Ares simuliert Spark-Systeme ohne LineTrail oder AlphaImage selbst (ParticleSystemExt), das VERA nicht portiert ([ares-anim-particles.md](ares-anim-particles.md)).
- **Tore an Wänden.** `CellClass::Is_Clear_To_Build` (`0x0047C620`) lässt ein Gebäude auf einer Mauerüberlagerung nur zu, wenn das platzierende Haus Eigentümer der Mauer ist; dann steht jeder `Gate=`-Typ auf jedem `Wall=yes`-Overlay und ein Typ steht auf seinem eigenen `ToOverlay=`-Overlay auf seiner beschädigten Stufe bei jedem Index, nicht nur bei GASAND, GAWALL und NAWALL. Ansonsten entscheiden die `[General]` WallTower- und Gate-Listen wie zuvor (Ares `10015780`, Hook `0x47C8AB`; `sim::build_site`). Das platzierte Tor verkauft dann die Mauer seines Besitzers von allen `Wall=yes` Auflagen unter seinem Fundament (Ares `100156F0`, Haken `0x440709`; `world_spawn::wall_unlimbo`). Einzelhandelsnamen GADUMY für jedes Tor; GAGATE_A ist ein `Gate=yes` Typ mit TechLevel -1.
- **Grabenlinien.** `IsTrench=` (BuildingTypeExt `+0x84`) macht einen Typ wie einen Feuersturmabschnitt verknüpfbar: Durch Platzieren wird die Lücke bis zu `GuardRange` Zellen zu einem gleichen Haus- oder verbündeten Graben derselben Art gefüllt, und der Platzierungscursor markiert diese Zellen (buildLines `100113D0`, IsLinkable `1000D770`; `sim::ares_firestorm`, [ares-firestorm.md](ares-firestorm.md)).
- **Grabendurchquerung.** Wenn ein Graben ausgewählt ist, dessen Bewohner passen könnten, zeigt der Cursor über einem anderen Gebäude, das `CanBeOccupied=` Platz hat, vom gleichen Grabentyp ist und dessen Standort innerhalb von 256 Leptonen liegt (ein direkter Nachbar), Enter vor jeder Aktienaktion (`100171B0`, Hook `0x44725F`, canTraverseTo `10011690`); Ares testet keinen Besitzer, und danach kommt ToggleSelect von Shift. Der Klick löst das TrenchRedirectClick-Ereignis aus (0x60, zehn Bytes: die Zelle des Zielgebäudes und das Quellgebäude; `10016F60`, Haken `0x443414`, RaiseTrenchRedirectClick `1006A170`), dessen Handler (`1006A540`) canTraverseTo erneut nach dem Gebäude der Zelle fragt und die Bewohner mit dem Kopf voran bewegt, den Feuerungsindex der Quelle über das hinaus neu startet zählt und gibt eine geleerte geplünderte Quelle an ihren früheren Besitzer zurück (doTraverseTo `100130E0`; `sim::ares_garrison`, `app::input::context_order`, `app::input::cursor`).
- **Passagierfilter.** `Passengers.Allowed` und `Passengers.Disallowed` (TechnoTypeExt `+0x4AC`/`+0x4B8`, Nur-Find-TechnoType-Listen) schalten den CAN_LOAD eines Trägers nach dem Typ des Absenders (IsPassengerAllowed `1003DD60`): Eine leere Liste „Zulässig“ lässt jeden Typ zu und „Disallowed“ verweigert dies. Jedes Gebäude antwortet NEGATORISCH nach seinem Leistungstest (`100174E0`, Haken `0x43C326`: Tunnel, Absorber, Bunker, Mühlen, Depots, Krankenhäuser gleichermaßen) und einem Einheitentransport an seinem ROGER (`1004C270`, Haken `0x73769E`; `sim::radio::receive`). Garnisonen sind nicht eingezäunt: Ihre Besatzer kommen durch `CanBeOccupiedBy` (`sim::ares_garrison`) herein.
- **Tunnel.** Ein Gebäude mit `Tunnel=` ist ein Eingang des Netzwerks seines Eigentümers dieses Typs (HouseExt `+0x64`, `sim::ares_tunnel`, gespeichert und gehasht). CAN_LOAD lässt einen Fuß zu, während das Netzwerk Platz unter `Passengers=` hat und sein `Size=` sich innerhalb des `SizeLimit=` des Gebäudes befindet, überspringt das Kontaktkapazitätstor und weist einen Controller oder einen gedankengesteuerten Sender mit einem Erfassungsmanager (`100174E0`) zurück; DOCK_NOW antwortet ROGER (`100176B0`). Infanterie kann auf jeden Eingang klicken (`100176E0`); Der Befehl einer Einheit parkt sie als ausstehenden Eintrag und ihr Zelleneintrag lässt das Gebäude wie ein `UnitAbsorb=` eins (`10017830`, `100177F0`) zu. Bei ihrer Ankunft betritt die Infanterie das Netzwerk des Gebäudeeigentümers und gliedert ihre eigenen Häuser (`10017760`, `10017870`): Fokus, Gattling und Fänger fallen gelassen, `EnterTransportSound=` abgespielt, in der Schwebe (EnterTunnel `10009000`). Selbstklicken auf einen Eingang, dessen Netzwerk einen Fuß enthält, entlädt ihn (`100173A0`): Der Klick ist der absorbierende Arm von `BuildingClass::ClickedAction_Object`, `ClickedMission(Unload)` am Gebäude (vt+0x378, `0x443534`), den Ares zu Tunneleingängen öffnet (`100172F0`, Haken `0x44351A`; VERAs Selbstklick `UnloadPassengers`). Bei der Unload-Mission werden die Mitglieder als letztes zuerst rausgeschickt, eines pro Sendung (UnloadOne `100098A0`, `sim::transport_unload`). Die Passagierpips eines `PipScale=Passengers` Eingangs zeigen das Netzwerk, so viele, wie GetPipMax und die MaxCap des Tunnels zulassen (GetPassengerPips `10044C90`: `Pip=` eines Infanteristen, sonst Frame 4; `ui_overlays::scale_pip_draws`). Wenn der letzte Eingang (kein anderes lebendiges, unbelebtes Gebäude der Art, das weder gebaut noch verkauft wird) stirbt oder gelöscht wird, stirbt das Netzwerk mit ihm, gutgeschrieben dem C4-Pflanzer oder dem Radierer (`100093C0`); Wenn es verkauft wird, wird jedes Mitglied auf seine Zelle gesetzt und verstreut (PlaceOne `10009810`).
- **Benutzerdefinierte Fundamentpunkte.** Ein Gebäude auf einem `Foundation=Custom` Fundament verwendet seinen `Foundation.X` als Fundamentbreite im Standard-Gebäudetyp GetPipMax (Ares `10010150`, Haken `0x45ECE0`, fortgesetzt bei `0x45ECED`; `ObjectType::pip_max`): Seine Tiberium- und Power-Punkte sind auf `width * 60 / 8` begrenzt, und alle anderen `PipScale=` behalten die TechnoType-Antwort.

## Nicht im Lieferumfang enthalten <a id="not-included"></a>

- Grabendurchquerung: Die Cursor- und Klickzeilen sind nur die einer Auswahl von Gebäuden; Eine gemischte Auswahl mit einem Graben bietet sie nicht an, und Strg+Alt über einem befreundeten Graben lässt die Standardantwort leer. Der TechnoExt `GarrisonedIn` des Insassen wird nicht beibehalten (nichts in 3.0 liest ihn); VERA verschiebt stattdessen den Trägerlenker des Insassen. Online lehnt das Netzwerktor von VERA ein Ereignis ab, dessen Quellgebäude das eines anderen Hauses ist, dem Ares vertraut.
- Tunnel: EnterTunnel löscht OnBridge nach Limbo statt davor (wie `board_passenger` es tut); UnloadOne behält ein Mitglied, dessen Suche nach der nächsten Zelle oder Unlimbo fehlschlägt, wobei Native ein Fahrzeug auf Zelle (0, 0) setzt oder es fallen lässt.
- `Passengers.Allowed`/`.Disallowed` steuert auch den Laderaum eines Flugzeugs (`10048D10`, Haken `0x41949F`), was VERA nicht vertritt (kein Einzelhandelsflugzeug befördert Passagiere).

## Haken <a id="hooks"></a>

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| `0x440709` | `100156F0` | BuildingClass_Put | ported: in the `Gate=` arm of `BuildingClass::Unlimbo`, a placed gate sells its owner's wall of any `Wall=yes` overlay under its foundation, the walls the placement hook `0x47C8AB` lets it stand on, not only overlays 0, 2 and 0x1A (`world_spawn::wall_unlimbo`) |
| `0x47C8AB` | `10015780` | CellClass_CanThisExistHere_GateOnWall | ported: `sim::build_site::overlay_admits` |
| `0x480534` | `10015740` | CellClass_AttachesToNeighbourOverlay | ported: `sim::cell_kernel::wall_connection_step` |
| `0x4574D2` | `10015E70` | BuildingClass_Infiltrate_Standard | nicht anwendbar: eine Neulackierung der Seitenleiste; VERA zeichnet die Seitenleiste bei jedem Frame neu |
| `0x457533` | `10015E70` | BuildingClass_Infiltrate_Standard | nicht zutreffend: wie oben |
| `0x509303` | `10015EE0` | HouseClass_AllyWith_unused | nicht anwendbar: gamemd `0x005092F0` hat keinen Anrufer |
| `0x4557BC` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw | nicht anwendbar: markiert ein getarntes feindliches Gebäude zum Neuzeichnen; VERA zeichnet jeden Frame neu |
| `0x455923` | `10016DF0` | BuildingClass_SensorArray_BuildingRedraw | nicht zutreffend: wie oben |
| `0x443414` | `10016F60` | BuildingClass_ActionOnObject | ported: `app::input::context_order::building_object_orders` raises event 0x60 (`AresTrenchRedirectRecord`; handler `Simulation::ares_respond_to_trench_redirect`); its Deactivated arm is `Simulation::click_order_receivers` ([ares-techno-hooks.md](ares-techno-hooks.md)) |
| `0x44725F` | `100171B0` | BuildingClass_GetActionOnObject_TargetABuilding | ported: `app::input::cursor::capability_cursor_for_hover` and the click release, through `Simulation::ares_can_traverse_to` |
| `0x4C6CCD` | `1006A540` | Networking_RespondToEvent | ported for 0x60: `decode_native_command_record` keeps the record raw and `apply_command` runs `Simulation::ares_respond_to_trench_redirect`; the 0x61 FirewallToggle arm has no raiser ([ares-firestorm.md](ares-firestorm.md)) |
| `0x64B704` | `1006A5F0` | sub_64B660_PayloadSize | ported: `sim::command::event_body_len` answers 10 for 0x60 (GetEventPayloadSize `1006A130`); 0x61 has no raiser |
| `0x64BE83` | `1006A620` | sub_64BDD0_PayloadSize1 | portiert: Wie oben bedient die eine Nutzlasttabelle beide Richtungen |
| `0x64C314` | `1006A660` | sub_64BDD0_PayloadSize2 | portiert: wie oben |
| `0x4586CA` | `10017220` | BuildingClass_KillOccupiers_EachOccupierKilled | ported: `passenger::garrison_eject::kill_building_occupants` runs evalRaidStatus before each assaulted occupant's kill; the vector still holds them all there, so only the all-killed hook `0x458729` can return a raided building |
| `0x43C326` | `100174E0` | BuildingClass_ReceivedRadioCommand_QueryCanEnter_Tunnel | ported: `sim::radio::receive::can_load`, IsPassengerAllowed included |
| `0x43C716` | `100176B0` | BuildingClass_ReceivedRadioCommand_RequestCompleteEnter_Tunnel | ported: `sim::radio::receive` DOCK_NOW |
| `0x44351A` | `100172F0` | BuildingClass_ActionOnObject_Tunnel | ported: the self-click `UnloadPassengers` (`app::input::context_order::self_click`), an Unload MegaMission on the building |
| `0x44731C` | `100173A0` | BuildingClass_GetActionOnObject_Tunnel | ported: `app::input::context_order` self click, `Command::UnloadPassengers` admission |
| `0x44D8A7` | `100174A0` | BuildingClass_Mi_Unload_Tunnel | ported: `transport_unload::ares_tunnel_mission_unload` |
| `0x442DF2` | `10017350` | BuildingClass_Demolish_Tunnel | ported: `crew_survival::spawn_building_survivors` |
| `0x44A37F` | `100173E0` | BuildingClass_Mi_Selling_Tunnel | ported: `production_sell::sale_survivors` |
| `0x71A995` | `100177B0` | TemporalClass_Update_Tunnel | portiert: `temporal` löschen |
| `0x73A23F` | `10017870` | UnitClass_UpdatePosition_Tunnel | ported: `movement::per_cell::unit_per_cell_absorber` |
| `0x73F606` | `100177F0` | UnitClass_IsCellOccupied_Tunnel | ported: `world::object_entry` |
| `0x741CE5` | `10017830` | UnitClass_SetDestination_Tunnel | ported: `movement::track_path` |
| `0x51ED8E` | `100176E0` | InfantryClass_GetActionOnObject_Tunnel | ported: `world::world_orders::entry_click_action` |
| `0x51A2AD` | `10017760` | InfantryClass_UpdatePosition_Tunnel | ported: `movement::per_cell::infantry_per_cell_enter` |
| `0x45ECE0` | `10010150` | BuildingTypeClass_GetMaxPips | ported: `ObjectType::pip_max` |
| `0x465550` | `10010120` | BuildingTypeClass_GetFoundationOutline | equivalent: gamemd `0x00465550` has no caller; the outline consumers read `Foundation::custom_outline` (`docking::building_dock`) |
| `0x465D4A` | `100101D0` | BuildingTypeClass_IsUndeployable | equivalent: `ObjectType::is_1x1_with_undeploy` reads `Foundation::dimensions`, the custom width and height |
| `0x483D94` | `10014B70` | CellClass_UpdatePassability | ported: `map::resolved_terrain::recalc_zone_type_with_buildings` in SetFirestormState's zone batch (`Simulation::ares_firestorm_update_pathfinding`); other Recalc writers residual ([ares-firestorm.md](ares-firestorm.md)) |
