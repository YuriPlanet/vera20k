---
layout: default
title: "Optionale Ares TechnoClass-Haken: Heiler, Deploy-Facing, Lücken und mehr"
lang: de
---

# Optionale Ares TechnoClass-Haken: Heiler, Deploy-Facing, Lücken und mehr <a id="optional-ares-technoclass-hooks-healers-deploy-facing-gaps-and-more"></a>

[English](../ares-techno-hooks.md) · [简体中文](../zh-CN/ares-techno-hooks.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build benötigt diese Hooks, wenn das Spiel Ares ([Ares](ares.md)) spielt; Andere Spiele behalten alle unten genannten Aktienpfade bei. Diese Seite behandelt die Hooks von `Ext/Techno/Hooks.cpp`, `Hooks.Deactivated.cpp`, `Hooks.Gap.cpp`, `Hooks.Mechanical.cpp`, `Hooks.Spotlights.cpp` und `Ext/TechnoType/Hooks.Weapons.cpp`; Die Tabelle am Ende gibt die Disposition jedes Einzelnen wieder. Hooks, die `ares-techno-types.md`, `ares-cloak-power.md`, `ares-veterancy.md` und die anderen Seiten bereits beschreiben, werden als „früher portiert“ angezeigt.

```ini
[MyTank]                     ; TechnoType
TurretROT=4                  ; secondary (turret) turn rate, else ROT
Passengers.BySize=no         ; the hold counts heads, not Size=
ImmuneToBerserk=yes          ; overrides ImmuneToPsionics vs Psychedelic
VeteranAbilities=RADIMMUNE   ; also POISONIMMUNE, PSIONICWEAPONIMMUNE
DeployDir=2                  ; 0..7, the facing a DeployingAnim deployer takes
VoiceRepair=MyRepairVoice    ; attack voice of a repairing weapon
GapRadiusInCells=10          ; read as a whole int
SuperGapRadiusInCells=12     ; read as a whole int
HasSpotlight=yes             ; any Techno, made at Unlimbo
```

## Heiler <a id="healers"></a>

Jede Heilwaffe (`GetWeaponDamageValue` unter Null) scannt die Infanterie-, Fahrzeug- und Flugzeugklassen (`or ebx,403Ch`, 1004E4A0, Haken 0x6F8EE3/0x6F8F1F), ein Heilfahrzeug akzeptiert jeden beschädigten Verbündeten in Evaluate_Candidate (1004E490, 0x6F7FC5) und der Heiler eines Computerhauses behält ein verbündetes Ziel und lässt ein nicht verbündetes zu gehen (1004E4C0, 0x6FA361). Die Feuerfehler akzeptieren alle beschädigten Techno (Einheit 1004E540, 0x741113; Infanterie 1004E270, 0x51C913) und der Feuerstatus ILLEGAL behält sie bei (1004E6E0, 0x736E8E; 1004E420, 0x520731). Eine sich bewegende Einheit mit Turm und einer Temporal-Klasse feuert, es sei denn, ihre SelectWeapon(NULL)-Waffe ist Temporal (1004BC80, 0x741206). Ein Schützenpanzer mit einem Chrono-Schützen bewegt sich also immer noch und feuert seine anderen Modi ab.

## Kampf, Transporte und Stimmen <a id="combat-transports-and-voices"></a>

Die Vergeltung von ReceiveDamage richtet sich gegen den offenen Transporter eines reitenden Angreifers (1004AD10, 0x702A38). Die Rangfähigkeiten RADIMMUNE, POISONIMMUNE, PSIONICWEAPONIMMUNE und PSIONICSIMMUNE verbinden sich mit den Typflags im Empfänger (1004A950, 0x701BFE); RADIMMUNE überspringt auch den Fußstrahlungsimpuls (10049490, 0x4DA584); `ImmuneToBerserk` überschreibt die psychedelische Immunität im Empfänger und den Feuerfehler (10049EF0, 0x6FC417). Ein `Passengers.BySize=no` Unit Hold vergleicht Köpfe mit `Passengers=` in seinen drei Raumtests und behält dabei den SizeLimit-Test bei (1004C150/1004C1D0/1004C210). Detach_All eines getarnten Trägers tötet seine angedockten Spawns nicht mehr (1004A910, 0x707B19). Das Temporal-Update gibt die JammerClass des Ziels frei (1004BB60, 0x71A84E). Eine MindControl-Pip-Skala zählt den Schaden der ersten MindControl-Waffe (1004B910, 0x7162B0). Die Angriffsstimme nimmt `VoiceRepair` an, dann die Groß-/Kleinschreibung beachtende `FV` VoiceIFVRepair, dann die Rangüberschreibung mit einem Elite-zu-Rookie-Fallback, dann einen `RandomRanged` Hauptzug über VoiceAttack (1004B1D0, 0x7090A8).

## Bewegung, Einsatz und Scheinwerfer <a id="movement-deploy-and-spotlights"></a>

`TurretROT` legt die Rate der sekundären Verkleidung im Einheiten- und Flugzeugbau fest (1004BC40, 0x735584; 10048AC0, 0x413FFA). Ein einfacher Deployer mit einem `DeployingAnim=` steht seinem `DeployDir` (andernfalls `[AudioVisual]`) in acht Runden gegenüber, bevor die Animation beginnt (1004C2D0, 0x739B8A), ein landender Jumpjet dreht sich nur mit einem DeployingAnim (100499F0, 0x54C767) und ein fliegender Deployer ohne DeployToLand setzt dort ein, wo er ist (1004C380, 0x739ADA). Jeder `HasSpotlight=` Techno erhält sein BuildingLight bei TechnoClass::Unlimbo (1004EDE0, 0x6F6D0E/0x6F6F20) und ersetzt damit die eigene Konstruktion des Gebäudes (1004EA10, 0x441163). Lückenradien sind die gesamten TechnoTypeExt-Ints (1004D330, 1004D250, 1004D170, 1004D1B0).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `sim/combat/threat_mask.rs`, `greatest_threat.rs`: Heilerklassen und Kandidaten; `sim/world/techno_ai.rs`: der Abwurf verbündeter Ziele.
- `sim/combat/fire_error.rs` und `fire_error_world.rs`: U6, U10, I2 und T26/T27; `sim/combat/world_fire.rs`: der ILLEGAL-Auslösezustand.
- `sim/combat/world_receiver.rs`: Vergeltungsquelle und Fußstrahlung; `sim/combat/receiver_call.rs`: die Empfängerimmunitäten.
- `rules/ares_techno_type.rs`: `ImmuneToBerserk`, `DeployDir`; `rules/ares_abilities.rs`: die Rangimmunitäten; `rules/object_type.rs`: Spaltradien, Zapfen max, `VoiceRepair`.
- `sim/radio/receive.rs`: NachGröße; `sim/world/lifecycle.rs`: Spotlight-Konstruktion und der Spawn-Manager vorwärts; `sim/temporal.rs`: der Störsender.
- `sim/unit_simple_deploy.rs`, `sim/world/jumpjet_cruise.rs`: DeployDir; `sim/world/selection_voice.rs`: die feuernde Stimme; `sim/world/world_spawn/construction.rs`: TurretROT.

## Reste <a id="residuals"></a>

- Deaktivierte Cursor- und Klickaktionen (`Hooks.Deactivated.cpp`): Die Zelle What_Action antwortet bei ihrem einen Eintrag mit 0 (`Simulation::cell_move_action`), die ClickedAction-Ablehnungen löschen ein Deaktiviertes Objekt von den Empfängern des Klicks (`Simulation::click_order_receivers`) und GetDeactivatedAction 10044AD0 bestimmt den Hover-Cursor des Objekts, das es besitzt (`capability_cursor_for_hover`). Die Klickpfade benötigen keine Sprossen pro Empfänger: Die Freigabe fragt jedes ausgewählte Objekt nach seiner eigenen What_Action und übergibt diese an seine ClickedAction (`0x4AE83A`, `0x4AE844`), deren deaktivierte Ablehnung nur Detonate (0x37) weitergibt, und GetDeactivatedAction antwortet Detonate nur für ein einzelnes ausgewähltes Objekt über sich selbst, das der Selbstklickproduzent sendet. Das Löschen der deaktivierten Empfänger ist daher gleichbedeutend. Wenn der Cursorbesitzer Deaktiviert ist, entscheidet seine Antwort über die gesamte Freigabe, sodass kein Objekt einen Befehl erhält (`ares_head_hook_selection_click`), auch unter Shift: Die Klassen-Hooks gehen Technos ToggleSelect (0x700107) voraus, und ihr Select oder 0 löscht die Auswahl, bevor sie auswählt (BandBox_LeftUp 0x4ABE4A). SelectBestObjectForAction ordnet einem EMPed-Objekt den Rang 1.
- Die Heilungsarme: Eine Einheit (1004E5A0, Haken 0x73FDBD) ersetzt den Standardarm in `Simulation::unit_repair_action` und ein Infanterist (1004E2E0, Haken 0x51E710) ersetzt die Standardreihen nach dem Verbündetentest in `Simulation::infantry_heal_action`. Mit Ares heilen beide alle beschädigten Verbündeten in der Reichweite der ausgewählten Waffe, es sei denn, ForceMove wird gehalten, und legen InfantryHeal/UnitRepair fest; Der Standard-Infanterist heilt nur einen beschädigten Infanteristen (0x51E73C) unter der Zeile 0x3C von SetCursorFromAction. Der Klick sendet den gleichen Angriff (`healer_object_action`, der zuerst die Infanteriereihen vor dem Arm anfordert). Über einem Objekt eines Hauses, mit dem es nicht verbündet ist, einschließlich eines Terrain-Objekts, antwortet ein Heiler-Infanterist mit AttackSupport (0x51E797): dem Pfeil, und Foots Fall 0x3B (0x4D74E0) setzt es auf Area Guard von sich selbst. Vor allen anderen Verbündeten wählt es (0x51E78B), aber ein Transport geht weiter zu den späteren Zeilen und Alts Move und Strg+Alts GuardArea bleiben bestehen. Über sich selbst übernimmt es den Selbstarm bei 0x51E748, GuardArea, es sei denn, sein Typ setzt `NoSelfGuardArea=yes` (10049710; `Simulation::infantry_healer_guards_itself`) oder es handelt sich nicht um einen Ingenieur unter mehreren ausgewählten Objekten, der den Angriff von Ctrl zuerst ablehnt (0x51E6B4). Foots Fall 0x3B wählt die Mission aus dem Schaden von Waffe 0 (0x4D7C93): Ein Heiler, dessen Waffe 0 nicht heilt, geht auf Selbstverteidigung (`attack_support_command`). Über einem Geländeobjekt ersetzt der AttackSupport des Arms Alts Move und Strg+Alts GuardArea, jedoch nicht Shifts ToggleSelect (`healer_supports_over_terrain`, `healer_terrain_key_order`). In einer Kampagne hält der Schwanz die Leichentuchsprosse des Bewegungsfußes über einem verhüllten Verbündeten (0x51E77F, `heal_arm_keys`). Diese erreichen nur Mods, da kein Einzelhandels-Infanterist heilt. Die Arme folgen in jedem Build dem Ares-Schalter des Spiels (`RuleSet::ares`), ebenso wie ihre Cursor durch den Ares-Cursor-Besitzer (`app::input::ares_cursor`).
- Init_1s Capture-Manager und Parasit für jeden Waffen-Slot und die Parasiten-Slot-Hooks (0x629804, 0x62A020, 0x62A7B1); der zeitliche Wechsel des Schützen (0x74642C, 0x74653C); Hover DeployToLand (0x513EAA, 0x514A21, 0x514DFE); der Occupier+VehicleThief-Ablauf (0x4D9A83).
- Im Einzelhandel ruhend: fliegende Träger (0x414338, 0x6B783B).
- Präsentation und Audio: Schadensfunken- und Rauchpartikelsystemlisten (0x6FAD49, 0x702894), Bewegungsgeräusche (0x4DAA68, 0x7101CF). Die Luftangriffsstimmen (0x41D5AE, 0x41D940) sind in `sim/airstrike.rs` portiert.
- Die AttachEffect-Animation, die den Temporal-Hook ausblendet.

## Allgemeine RulesExt-Schlüssel <a id="rulesext-general-keys"></a>

In einem Spiel, in dem Ares gespielt wird, werden die folgenden RulesExt-Schlüssel `[General]` und `[AudioVisual]` von `AresGeneralRules` (`rules/native_processing.rs`) in LoadBeforeTypeData (`1002AB60`) oder LoadAfterTypeData (`1002A800`) mit den Standardeinstellungen des Konstruktors (`1002A360`) gelesen. Ein Spiel ohne Ares nutzt keinen von ihnen.

```ini
[General]
TeamRetaliate=no              ; read, not consumed (see below)
AIFriendlyDistance=           ; unset: AISafeDistance
StartInMultiplayerUnitCost=   ; unset: the average cost
EnemyWrench=yes
[AudioVisual]
DiskLaserAnimEnabled=no
InfantryElectrocuted=         ; Find only; unset: ELECTRO, else AnimTypes[1]
```

### Wo VERA20K sie besitzt <a id="where-vera20k-owns-them"></a>

- `rules/ruleset.rs`: die InfDeath=5-Animation (InfantryClass_ReceiveDamage_ ElectricDeath `1002C930`, Hook `0x518744`), aufgelöst anhand der endgültigen AnimType-Registrierung.
- `sim/team_script_vm/actions.rs`: Skriptaktion 54 gruppiert sein Argument plus `AIFriendlyDistance` (sonst `AISafeDistance`) Zellen von der Basis (`1003A2A0`, Hook `0x6EFB69`); Aktion 53 sammelt ihr Argument plus `AISafeDistance` von der feindlichen Basis (`1003A270`, Haken `0x6EF8A1`).
- `sim/scenario_bootstrap.rs`: Ein Satz `StartInMultiplayerUnitCost` Preise pro Starteinheit (`1001EE10`, Haken `0x5D6D9A`).
- `sim/world/disk_laser.rs`: Der Treffer eines Scheibenlasers lässt seinen Sprengkopf aufblitzen und spielt mit `DiskLaserAnimEnabled` seine Schadensanimation ab (`1004CFF0`, Haken `0x4A76ED`).
- `app/presentation/ui_overlays.rs`: `EnemyWrench`, die Warp-Tests, Rahmen und Versatz des Reparaturschlüssels und die Abschaltmarkierung über einem Gebäude, dessen Besitzer es ausgeschaltet hat, für diesen Spieler und Beobachter (`10049FE0`, Haken `0x6F526C`; es gilt nur für Gebäude, nicht für deaktivierte Einheiten). Die Passagier-Pips (`1004A280`, Hook `0x709D38`) nehmen TechnoExt::GetPassengerPips (`10044C90`): nur einen Typ `PipScale=Passengers`, der letzte Passagier zuerst, jeder an den linken Pips befestigt, einen Lückenschritt nach dem ersten Pips eines Schützen, `Passengers.BySize`, und das Netzwerk eines Tunnels; Ein anderer PipScale zeichnet stattdessen seine eigene Skala.

### Nicht abgedeckt <a id="not-covered"></a>

- `TeamRetaliate` (`1003A180`, Hook `0x6EB432`) wird von `team_ai::ares_team_retaliate` ([ares-warhead-residuals.md](ares-warhead-residuals.md)) verbraucht.
- `CanMakeStuffUp` (`100677B0`, Haken `0x687C16`; `100680F0`, Haken `0x55AFB3`): Ares' zufälliges VeteranRatio/BuildSpeed/BuildupTime schreibt die unveränderlichen Regeln und seine 90-Frame-Infanterie-Panik wird nicht portiert.
- `Message.SilosNeeded` (`10024AE0`, Hook `0x4F8C23`) wird gelesen, aber nicht gedruckt: Die EVA-Zeile des Silo-Nags spielt (`sim/house_eva.rs`), seine Nachrichtenzeile benötigt ein Client-Nachrichtenereignis ([ares-tiberium.md](ares-tiberium.md)).
- `UnitsUnsellable`: der Einheitenverkauf auf einem Depot ([ares-reverse-engineering.md](ares-reverse-engineering.md)).
- Die Standardwerte für `HunterSeeker*` sind [ares-hunter-seeker.md](ares-hunter-seeker.md).

## Hakentisch <a id="hook-table"></a>

Portiert: In dieser Kette portiert. Äquivalent: VERA verhält sich bereits so; Der Code zitiert jetzt den Hook. Nicht zutreffend: Es existiert kein VERA-Gegenstück. Hooks, die die 3.0-DLL entfernt hat (34 in diesen Dateien), werden nicht aufgeführt.

### Hooks.cpp <a id="hookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `413FFA` | AircraftClass_Init_TurretROT | `10048AC0` | portiert: Flugzeug sekundär ausgerichtet TurretROT |
| `414338` | AircraftClass_Put_SpawnHigh | `10048C10` | Rest: Gespawnte Flugzeuge behalten ihren Start Z (fliegende Träger) |
| `415544` | AircraftClass_Mi_Unload_Blocked | `10048B30` | portiert: [ares-transports.md](ares-transports.md) |
| `415CA6` | AircraftClass_Paradrop_Units | `10048BA0` | portiert: `sim::aircraft::drop_payload` ([ares-country-paradrop.md](ares-country-paradrop.md)) |
| `415DF6` | AircraftClass_Paradrop_Carryall | `10048B80` | portiert: [ares-transports.md](ares-transports.md) |
| `41668B` | AircraftClass_ReceiveDamage | `10048C50` | früher portiert |
| `416C3A` | AircraftClass_Carryall_Unload_Facing | `10048920` | portiert: [ares-transports.md](ares-transports.md) |
| `416C4D` | AircraftClass_Carryall_Unload_DestroyCargo | `100488C0` | portiert mit einem Rest: [ares-transports.md](ares-transports.md) |
| `416C94` | AircraftClass_Carryall_Unload_UpdateCargo | `10048A10` | portiert: [ares-transports.md](ares-transports.md) |
| `416CF4` | AircraftClass_Carryall_Unload_Guard | `100489D0` | portiert: [ares-transports.md](ares-transports.md) |
| `416E37` | AircraftClass_Mi_MoveCarryall_CanTote | `10048B00` | portiert: [ares-transports.md](ares-transports.md) |
| `417D75` | AircraftClass_GetActionOnObject_CanTote | `10048A60` | portiert: [ares-transports.md](ares-transports.md) |
| `417DD2` | AircraftClass_GetActionOnObject_NoManualUnload | `10048A90` | früher portiert |
| `41946B` | AircraftClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `10048CF0` | portiert: [ares-transports.md](ares-transports.md) |
| `41949F` | AircraftClass_ReceivedRadioCommand_SpecificPassengers | `10048D10` | portiert: [ares-transports.md](ares-transports.md) |
| `41BE80` | ObjectClass_DrawRadialIndicator | `10049A70` | portiert: `app::presentation::radial_indicators` mit `ObjectType::ares_techno_radial_radius`, für die ausgewählten Nicht-Gebäude |
| `41D5AE` | AirstrikeClass_PointerGotInvalid_AirstrikeAbortSound | `10048DE0` | portiert: `sim::airstrike` |
| `41D940` | AirstrikeClass_Fire_AirstrikeAttackVoice | `10048D60` | portiert: `sim::airstrike` |
| `446EE2` | BuildingClass_Place_InitialPayload | `10048EB0` | portiert: [ares-transports.md](ares-transports.md) |
| `44A03C` | BuildingClass_Mi_Selling_Transfer | `10048E90` | früher portiert |
| `4566B0` | BuildingClass_GetRangeOfRadial_Radius | `10048E60` | portiert: der Gebäuderadius (`rules::object_type`); Die Indikatoren anderer Technos sind 0x41BE80, portiert |
| `471C96` | CaptureManagerClass_CanCapture | `10048ED0` | früher portiert |
| `4D718C` | FootClass_Put_InitialPayload | `100491B0` | portiert: [ares-transports.md](ares-transports.md) |
| `4D85E4` | FootClass_UpdatePosition_TiberiumDamage | `10049280` | früher portiert |
| `4D98C0` | FootClass_Destroyed | `10049080` | portiert: die DontScore/Insignificant-Tore und `EVA.Lost` ([ares-warhead-residuals.md](ares-warhead-residuals.md)) |
| `4D9920` | FootClass_SelectAutoTarget_Cloaked | `100491E0` | früher portiert |
| `4D9A83` | FootClass_PointerGotInvalid_OccupierVehicleThief | `10049180` | Rest: Ablauf des Occupier+VehicleThief-Ziels |
| `4D9EBD` | FootClass_CanBeSold_SellUnit | `10048FD0` | früher portiert |
| `4DA584` | FootClass_Update_RadImmune | `10049490` | portiert: RADIMMUNE überspringt Fußstrahlung |
| `4DA8B2` | FootClass_Update_AnimRate | `100493D0` | früher portiert |
| `4DAA68` | FootClass_Update_MoveSound | `10049460` | Rest: Ton unter einem Magnetron bewegen (Audio) |
| `4DECAE` | FootClass_Crash_Spin | `10049050` | früher portiert |
| `4DFE00` | FootClass_GarrisonStructure_TakeVehicle | `10049130` | früher portiert |
| `513EAA` | HoverLocomotionClass_UpdateHover_DeployToLand | `10049670` | Rest: Hover DeployToLand Landung |
| `514A21` | HoverLocomotionClass_ILocomotion_Process_DeployToLand | `10049550` | Rest: Hover DeployToLand Landung |
| `514DFE` | HoverLocomotionClass_ILocomotion_MoveTo_DeployToLand | `10049510` | Rest: Hover DeployToLand Landung |
| `519675` | InfantryClass_UpdatePosition_BeforeInfantrySpecific | `10049820` | früher portiert |
| `5198AD` | InfantryClass_UpdatePosition_EnteredGrinder | `100498D0` | portiert: `sim::reverse_engineering` (ares-reverse-engineering.md) |
| `51CE9A` | InfantryClass_Idle | `10049740` | früher portiert |
| `51E748` | InfantryClass_GetActionOnObject_NoSelfGuardArea | `10049710` | portiert: `Simulation::infantry_healer_guards_itself` |
| `51E7BF` | InfantryClass_GetActionOnObject_CanCapture | `10049690` | früher portiert |
| `51F76D` | InfantryClass_Unload | `10049790` | früher portiert |
| `5202F9` | InfantryClass_UpdateVehicleThief_Check | `10049970` | Äquivalent: VehicleThief oder CanDrive gibt Folgendes zu |
| `5203F7` | InfantryClass_UpdateVehicleThief_Hijack | `100499A0` | früher portiert |
| `52138C` | InfantryClass_UpdateDeployment_Deso2 | `100497F0` | früher portiert |
| `5215F9` | InfantryClass_UpdateDeployment_Deso1 | `100497C0` | früher portiert |
| `5240BD` | InfantryTypeClass_LoadFromINI_DamageSparks | `100499E0` | portiert: Das Pro-Pass-Freimachen der Infanterie-Spark-Flagge wird übersprungen (`RulesPassProcessor::process_techno_family`) |
| `53C450` | TechnoClass_CanBePermaMC | `10049DA0` | früher portiert |
| `54C767` | JumpjetLocomotionClass_State4_54C550_DeployDir | `100499F0` | portiert: Jumpjet DeployDir nur mit einem DeployingAnim |
| `5F3FB2` | ObjectClass_Update_MaxFallRate | `10049BA0` | früher portiert |
| `629804` | ParasiteClass_UpdateSquiddy | `10049C60` | Rest: Parasitenwaffen-Slot (Init_1 Parasitenteil) |
| `62A020` | ParasiteClass_Update | `10049C30` | Rest: Parasitenwaffen-Slot (Init_1 Parasitenteil) |
| `62A7B1` | Parasite_ExitUnit | `10049C90` | Rest: Parasitenwaffen-Slot (Init_1 Parasitenteil) |
| `6B783B` | SpawnManagerClass_Update_SpawnHigh | `10049CC0` | Rest: Fliegender Träger zielt auf Spawns auf seine Zelle |
| `6F3283` | TechnoClass_CanScatter_KillDriver | `10049F90` | früher portiert |
| `6F407D` | TechnoClass_Init_1 | `1004A530` | früher portiert: Zeitlicher Slot; Capture Manager und Parasit eines beliebigen Slots sind Rest |
| `6F4103` | TechnoClass_Init_2 | `1004A870` | Äquivalent: überspringt die Lagerverwalter; Init_1 ersetzt sie |
| `6F526C` | TechnoClass_DrawExtras_PowerOff | `10049FE0` | portiert: das Schlüsseltor, Rahmen und Versatz und die Ausschaltmarkierung (`app/presentation/ui_overlays.rs`) |
| `6F6A58` | TechnoClass_DrawHealthBar_HidePips_KillDriver | `1004A260` | früher portiert |
| `6F6AC9` | TechnoClass_Remove | `1004B140` | früher portiert |
| `6F826E` | TechnoClass_CanAutoTargetObject_CivilianEnemy | `10049D00` | früher portiert |
| `6F9E50` | TechnoClass_Update | `1004B320` | früher portiert |
| `6FA743` | TechnoClass_Update_SelfHeal | `1004B820` | früher portiert |
| `6FACD9` | TechnoClass_Update_DamageSparks | `1004B760` | früher portiert |
| `6FAD49` | TechnoClass_Update_SparkParticles | `1004B870` | Rest: DamageSparksParticleSystems |
| `6FC0D3` | TechnoClass_CanFire_DisableWeapons | `10049EA0` | früher portiert |
| `6FC417` | TechnoClass_CanFire_PsionicsImmune | `10049EF0` | portiert: PSIONICSIMMUNE und ImmuneToBerserk vs Psychedelic |
| `6FE31C` | TechnoClass_Fire_AllowDamage | `1004A370` | früher portiert |
| `6FF28F` | TechnoClass_Fire_BerserkROFMultiplier | `1004A3D0` | früher portiert |
| `700536` | TechnoClass_GetActionOnObject_NoManualFire | `1004A460` | früher portiert |
| `7008D4` | TechnoClass_GetActionOnCell_NoManualFire | `1004A430` | früher portiert |
| `700EEC` | TechnoClass_CanDeploySlashUnload_NoManualUnload | `10049E70` | früher portiert |
| `7014D5` | TechnoClass_ChangeOwnership_RadarJammer | `10049FB0` | früher portiert |
| `701914` | TechnoClass_ReceiveDamage_Damaging | `1004ACF0` | früher portiert: Schädliche Flagge, gelesen vom Aftermath-Hook |
| `701BFE` | TechnoClass_ReceiveDamage_Abilities | `1004A950` | portiert: Rangimmunitäten und ImmuneToBerserk hier abgeschlossen; Haustor früher |
| `702050` | TechnoClass_ReceiveDamage_SuppressUnitLost | `1004B020` | früher portiert |
| `702185` | TechnoClass_ReceiveDamage_OverrideVoiceDie | `1004ADA0` | früher portiert |
| `7021F5` | TechnoClass_ReceiveDamage_OverrideDieSound | `1004AD60` | früher portiert |
| `702200` | TechnoClass_ReceiveDamage_SpillTiberium | `1004AEC0` | früher portiert |
| `702216` | TechnoClass_ReceiveDamage_TiberiumHeal | `1004B050` | früher portiert |
| `702819` | TechnoClass_ReceiveDamage_Aftermath | `1004AB50` | früher portiert |
| `702894` | TechnoClass_ReceiveDamage_SmokeParticles | `1004AE20` | Rest: DamageSmokeParticleSystems |
| `702A38` | TechnoClass_ReceiveDamage_OpenTopped | `1004AD10` | portiert: Vergeltung wendet sich gegen den offenen Transport |
| `702CFE` | TechnoClass_ReceiveDamage_PreventScatter | `1004ADE0` | früher portiert: PreventScatter |
| `702E64` | TechnoClass_RegisterDestruction_Bounty | `1004B100` | früher portiert |
| `707B19` | TechnoClass_PointerGotInvalid_SpawnCloakOwner | `1004A910` | portiert: Tarnträger behält seine Spawns |
| `7087EB` | TechnoClass_ShouldRetaliate_KillDriver | `1004B2D0` | früher portiert |
| `7090A8` | TechnoClass_SelectFiringVoice | `1004B1D0` | portiert: `sim::world::selection_voice` |
| `7091D6` | TechnoClass_CanPassiveAquire_KillDriver | `10049F70` | früher portiert |
| `709D38` | TechnoClass_DrawPipscale_Passengers | `1004A280` | portiert: `scale_pip_draws` mit GetPassengerPips `10044C90` (`app/presentation/ui_overlays.rs`) |
| `70BE80` | TechnoClass_ShouldSelfHealOneStep | `1004B2F0` | früher portiert |
| `70DEBA` | TechnoClass_UpdateGattling_Cycle | `1004B6C0` | früher portiert |
| `70E2B0` | TechnoClass_IronCurtain | `1004A880` | früher portiert |
| `7101CF` | FootClass_ImbueLocomotor | `10049160` | Rest: Ton unter einem Magnetron bewegen (Audio) |
| `7162B0` | TechnoTypeClass_GetPipMax_MindControl | `1004B910` | portiert: MindControl-Pips von der MindControl-Waffe |
| `718275` | TeleportLocomotionClass_MakeRoom | `1004B980` | früher portiert |
| `71A84E` | TemporalClass_UpdateA | `1004BB60` | portiert: Zeitlich gibt den Zielradar-Störsender frei |
| `71A917` | TemporalClass_Update_Erase | `1004BBC0` | früher portiert |
| `732C30` | TechnoClass_IDMatches | `1004A490` | früher portiert |
| `735584` | UnitClass_CTOR_TurretROT | `1004BC40` | portiert: Einheit sekundär gegenüber TurretROT |
| `73758A` | UnitClass_ReceivedRadioCommand_QueryEnterAsPassenger_KillDriver | `1004C250` | früher portiert |
| `73762B` | UnitClass_ReceivedRadioCommand_BySize1 | `1004C150` | portiert: Passengers.BySize=no zählt Köpfe |
| `73769E` | UnitClass_ReceivedRadioCommand_SpecificPassengers | `1004C270` | portiert: `sim::radio::receive::unit_can_enter_radio` (Passagiere.Erlaubt/Nicht erlaubt, [ares-building-hooks.md](ares-building-hooks.md)) |
| `73778F` | UnitClass_ReceivedRadioCommand_BySize2 | `1004C190` | nicht anwendbar: Unit DockNow (0x15) Arm ist nicht vertreten |
| `73782F` | UnitClass_ReceivedRadioCommand_BySize3 | `1004C1D0` | portiert: Passengers.BySize=no zählt Köpfe |
| `737994` | UnitClass_ReceivedRadioCommand_BySize4 | `1004C210` | portiert: Passengers.BySize=no zählt Köpfe |
| `737F97` | UnitClass_ReceiveDamage | `1004C0E0` | früher portiert |
| `738749` | UnitClass_Destroy_TiberiumExplosive | `1004BD90` | früher portiert |
| `739956` | UnitClass_Deploy_Transfer | `10048E90` | früher portiert |
| `739ADA` | UnitClass_SimpleDeploy_Height | `1004C380` | portiert: einfacher Einsatz in der Luft; InAir nur für DeployToLand |
| `739B8A` | UnitClass_SimpleDeploy_Facing | `1004C2D0` | portiert: Der einfache Deployer wendet sich zuerst an DeployDir |
| `739F21` | UnitClass_UpdatePosition_Visceroid | `1004C530` | portiert: `Simulation::ares_visceroid_merge`, ein Rohtypspeicher in `[General] LargeVisceroid` ([ares-tiberium.md](ares-tiberium.md)) |
| `73A1BC` | UnitClass_UpdatePosition_EnteredGrinder | `1004C460` | portiert: `sim::reverse_engineering`, mit der Entführer-Rückerstattung (ares-reverse-engineering.md) |
| `73DE90` | UnitClass_Mi_Unload_SimpleDeployer | `1004C070` | portiert: [ares-transports.md](ares-transports.md) |
| `740031` | UnitClass_GetActionOnObject_NoManualUnload | `1004BEF0` | früher portiert |
| `74031A` | UnitClass_GetActionOnObject_NoManualEnter | `1004BEA0` | früher portiert |
| `741206` | UnitClass_CanFire | `1004BC80` | portiert: Sich bewegendes Schützenpanzer feuert, es sei denn, seine Schützenwaffe ist Temporal |
| `741613` | UnitClass_ApproachTarget_OmniCrusher | `1004BC10` | früher portiert |
| `7418AA` | UnitClass_CrushCell_CrushDamage | `1004BCE0` | früher portiert |
| `7441B6` | UnitClass_MarkOccupationBits | `1004BFF0` | portiert: `track_host::track_raw_mark_at` zeichnet die markierte Ebene auf (`GameEntity::ares_alt_occupation`) |
| `744216` | UnitClass_UnmarkOccupationBits | `1004C3E0` | portiert: `track_host::track_raw_mark_at` löscht auch das aufgezeichnete Flugzeug; VERAs Einzelhandelsbrückenüberquerungen und -einbrüche markieren und räumen eine Ebene, sodass sie nur für eine deckhohe Einheit über einer Zelle ohne Brückenbit von Bedeutung sind |
| `74642C` | UnitClass_ReceiveGunner | `1004C110` | Rest: zeitlicher Wechsel des Schützen |
| `74653C` | UnitClass_RemoveGunner | `1004C2A0` | Rest: zeitlicher Wechsel des Schützen |
| `746B89` | UnitClass_GetUIName | `1004BF20` | früher portiert |
| `746C55` | UnitClass_GetUIName_Space | `1004BF90` | früher portiert |
| `747BCF` | UnitTypeClass_LoadFromINI_Turrets | `1004C620` | früher portiert |

### Hooks.Deactivated.cpp <a id="hooksdeactivatedcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `417CCB` | AircraftClass_GetActionOnObject_Deactivated | `1004CB00` | portiert: deaktivierte Sprossen (siehe Reste) |
| `417F83` | AircraftClass_GetActionOnCell_Deactivated | `1004CAE0` | portiert: deaktivierte Sprossen (siehe Reste) |
| `4436F7` | BuildingClass_ActionOnCell_Deactivated | `1004CB30` | portiert: deaktivierte Sprossen (siehe Reste) |
| `447218` | BuildingClass_GetActionOnObject_Deactivated | `1004CB70` | portiert: deaktivierte Sprossen (siehe Reste) |
| `447548` | BuildingClass_GetActionOnCell_Deactivated | `1004CB50` | portiert: deaktivierte Sprossen (siehe Reste) |
| `4D74EC` | FootClass_ActionOnObject_Deactivated | `1004CBC0` | portiert: deaktivierte Sprossen (siehe Reste) |
| `4D7D58` | FootClass_ActionOnCell_Deactivated | `1004CBA0` | portiert: deaktivierte Sprossen (siehe Reste) |
| `51D0DD` | InfantryClass_Scatter | `1004CC60` | früher portiert |
| `51E440` | InfantryClass_GetActionOnObject_Deactivated | `1004CC30` | portiert: deaktivierte Sprossen (siehe Reste) |
| `51F808` | InfantryClass_GetActionOnCell_Deactivated | `1004CC10` | portiert: deaktivierte Sprossen (siehe Reste) |
| `5200B3` | InfantryClass_UpdatePanic | `1004CC80` | früher portiert |
| `70FBE0` | TechnoClass_Activate | `1004CCB0` | portiert: `Simulation::techno_reactivate`, mit der werkseitigen Warteschlangenaktualisierung und dem Sound-Mutex |
| `70FC90` | TechnoClass_Deactivate | `1004CDC0` | portiert: `Simulation::techno_deactivate`, mit der werkseitigen Warteschlangenaktualisierung und dem Sound-Mutex |
| `736135` | UnitClass_Update_Deactivated | `1004CFD0` | früher portiert |
| `73C143` | UnitClass_DrawVXL_Deactivated | `1004CEA0` | früher portiert |
| `73DBF9` | UnitClass_Mi_Unload_Decactivated | `1004CF80` | früher portiert |
| `73FD5A` | UnitClass_GetActionOnObject_Deactivated | `1004CF50` | portiert: deaktivierte Sprossen (siehe Reste) |
| `7404B9` | UnitClass_GetActionOnCell_Deactivated | `1004CF30` | portiert: deaktivierte Sprossen (siehe Reste) |

### Hooks.Gap.cpp <a id="hooksgapcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `44E2B0` | BuildingClass_Mi_Unload_LargeGap | `1004D1B0` | portiert: die int-Radien (`toggle_gap_supercharge`). Ares agiert nur, wenn sich die Ladung ändert, daher überspringt es das Entfernen des Bestands und das erneute Hinzufügen von Leergut für einen ungeladenen Generator, der nicht betriebsbereit ist (`0x44E30E..0x44E326`): Äquivalent: Der Betriebsrand (`0x454B91..0x454BEB`, Ares `0x454BDC`) entfernt eine Lücke, die der laufende Client bis zum Ende dieses Updates in beiden Fällen hat, und das Hinzufügen des Bestands hinterlegt nichts, solange er nicht betriebsbereit ist |
| `454BDC` | BuildingClass_UpdatePowered_LargeGap | `1004D250` | portiert: int GapRadiusInCells |
| `4566D5` | BuildingClass_GetRangeOfRadial_LargeGap | `1004D170` | portiert: int radius in GetSensorRange |
| `65731F` | RadarClass_UpdateMinimap_Lock | `1004D2C0` | nicht anwendbar: Radaroberflächensperre (DirectDraw-Leistung) |
| `65757C` | RadarClass_UpdateMinimap_Unlock | `1004D2F0` | nicht anwendbar: Radaroberfläche entsperren |
| `657CF2` | MapClass_MinimapChanged_Lock1 | `1004D270` | nicht anwendbar: Minikarten-Oberflächensperre |
| `657D35` | MapClass_MinimapChanged_Unlock1 | `1004D2A0` | nicht anwendbar: Minikartenoberfläche entsperren |
| `657D3D` | MapClass_MinimapChanged_Lock2 | `1004D270` | nicht anwendbar: Minikarten-Oberflächensperre |
| `657D8A` | MapClass_MinimapChanged_Unlock2 | `1004D2A0` | nicht anwendbar: Minikartenoberfläche entsperren |
| `6FB1B5` | TechnoClass_CreateGap_LargeGap | `1004D330` | portiert: int GapRadiusInCells |
| `6FB306` | TechnoClass_CreateGap_Optimize | `1004D360` | Äquivalent: gleiche Zellenschreibvorgänge, weniger GetCellAt-Aufrufe |
| `6FB4A3` | TechnoClass_CreateGap_LargeGap | `1004D330` | portiert: int GapRadiusInCells |
| `6FB5F0` | TechnoClass_DeleteGap_Optimize | `1004D3A0` | Äquivalent: gleiche Zellenschreibvorgänge, weniger GetCellAt-Aufrufe |

### Hooks.Mechanical.cpp <a id="hooksmechanicalcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `51C913` | InfantryClass_CanFire_Heal | `1004E270` | portiert: Sanitäter feuert auf jeden beschädigten Techno |
| `51E710` | InfantryClass_GetActionOnObject_Heal | `1004E2E0` | portiert: `Simulation::infantry_heal_action` (siehe Residuen) |
| `520731` | InfantryClass_UpdateFiringState_Heal | `1004E420` | portiert: Sanitäter behält jedes beschädigte Techno-Ziel |
| `6F7FC5` | TechnoClass_CanAutoTargetObject_Heal | `1004E490` | portiert: Heilfahrzeug nimmt jeden beschädigten Verbündeten auf |
| `6F8EE3` | TechnoClass_FindTargetType_Heal | `1004E4A0` | portiert: Heiler-Zielklassen 0x403C |
| `6F8F1F` | TechnoClass_FindTargetType_Heal | `1004E4A0` | portiert: Heiler-Zielklassen 0x403C |
| `6FA361` | TechnoClass_Update_LoseTarget | `1004E4C0` | portiert: Computerheiler behält Verbündete, lässt Feinde fallen |
| `736E8E` | UnitClass_UpdateFiringState_Heal | `1004E6E0` | portiert: Heileinheit behält jedes beschädigte Techno-Ziel |
| `73FDBD` | UnitClass_GetActionOnObject_Heal | `1004E5A0` | portiert: `Simulation::unit_repair_action` (Ares-Arm) |
| `741113` | UnitClass_CanFire_Heal | `1004E540` | portiert: Heileinheit feuert auf jedes beschädigte Techno |

### Hooks.Spotlights.cpp <a id="hooksspotlightscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `435820` | BuildingLightClass_CTOR | `1004EA20` | Äquivalent: TechnoExt::Spotlight ist der eigene Zeiger |
| `435BFA` | BuildingLightClass_Draw_Start | `1004EB30` | früher portiert |
| `435CD3` | BuildingLightClass_Draw_Spotlight | `1004EAC0` | früher portiert |
| `436072` | BuildingLightClass_Draw_430 | `1004EAA0` | Äquivalent: StartHeight-basierte Balkenhöhen |
| `4360D8` | BuildingLightClass_Draw_400 | `1004EA70` | Äquivalent: StartHeight-basierte Balkenhöhen |
| `4360FF` | BuildingLightClass_Draw_250 | `1004EA40` | Äquivalent: StartHeight-basierte Balkenhöhen |
| `436459` | BuildingLightClass_Update | `1004EC10` | früher portiert |
| `436A2D` | BuildingLightClass_PointerGotInvalid_OwnerCloak | `1004EBC0` | früher portiert |
| `4370C0` | BuildingLightClass_SDDTOR | `1004EBE0` | Äquivalent: Destruktor löscht den eigenen Zeiger |
| `441163` | BuildingClass_Put_DontSpawnSpotlight | `1004EA10` | portiert: Bauleuchte aus dem Hause Techno Hook |
| `6F6D0E` | TechnoClass_Put_1 | `1004EDE0` | portiert: HasSpotlight Techno bekommt sein Licht bei Unlimbo |
| `6F6F20` | TechnoClass_Put_2 | `1004EDE0` | portiert: HasSpotlight Techno bekommt sein Licht bei Unlimbo |

### Hooks.Weapons.cpp <a id="hooksweaponscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `5F8084` | ObjectTypeClass_UnloadTurretArt | `100423B0` | Äquivalent: kein 18-Slot-Voxel an freies gebunden |
| `5F8277` | ObjectTypeClass_Load3DArt_NoSpawnAlt1 | `10041280` | portiert: Das NoSpawnAlt `<Image>WO`-Paar einer Einheit ist erforderlich, unabhängig von seinem `Turret=` (`rules::voxel_model_plan`) |
| `5F848C` | ObjectTypeClass_Load3DArt_NoSpawnAlt2 | `100413A0` | portiert: Überspringt die Standard-WO-Ladung in den Turmschlitz (`rules::voxel_model_plan`) |
| `73B6E3` | UnitClass_DrawVXL_NoSpawnAlt | `10041460` | Äquivalent: Der Unit Draw liest das `{type}WO` Paar namentlich in jedem Build (`voxel_frame_catalog::unit_atlas_variants`); Rest: Eine `Turret=yes` NoSpawnAlt-Einheit zeichnet diesen Körper ohne seinen Turm, während Ares den Turm darüber zieht (Einzelhandel und Brute Force haben keinen solchen Typ) |
| `5F9634` | ObjectTypeClass_LoadFromINI | `100413B0` | portiert: Ein TechnoType, der nach Ares-Art gelesen wird, lautet `AlternateTheaterArt` (`ObjectImageState::read_ares_alternate_theater_art`); sein Konsument Load2DArt (`10041040`, Hook `0x5F9070`) wird in `ObjectImageState::load_unowned_shp` portiert: Bild plus Theaterbuchstabe, einmal, wenn die Kunst-INI diesen Abschnitt hat, anstelle von AlternateArcticArt |
| `5F865F` | ObjectTypeClass_Load3DArt_Turrets | `10042220` | Äquivalent: Die Revolver-Voxel-Aufzählung hat keine 18-Grenze |
| `5F887B` | ObjectTypeClass_Load3DArt_Barrels | `10042090` | Äquivalent: Barrel-Voxel-Aufzählung hat keine 18-Grenze |
| `70DC70` | TechnoClass_SwitchGunner | `10042480` | früher portiert |
| `7128C0` | TechnoTypeClass_LoadFromINI_Weapons1 | `10042570` | Äquivalent: LoadWeapons-Reader (WeaponSlots) |
| `715B1F` | TechnoTypeClass_LoadFromINI_Weapons2 | `10042590` | Äquivalent: art FLH-Block gelesen von LoadWeapons |
| `7177C0` | TechnoTypeClass_GetWeapon | `10042510` | Äquivalent: Erweiterung Waffendatensätze |
| `7177E0` | TechnoTypeClass_GetEliteWeapon | `100424E0` | Äquivalent: Erweiterung Waffendatensätze |
| `717890` | TechnoTypeClass_SetWeaponTurretIndex | `100425A0` | Äquivalent: Verlängerungsrevolvertisch |
| `7178B0` | TechnoTypeClass_GetWeaponTurretIndex | `10042540` | Äquivalent: Verlängerungsrevolvertisch |
| `73B90E` | UnitClass_DrawVXL_Barrels1 | `100425D0` | Äquivalent: draw liest indizierte Voxel unbegrenzt |
| `73BCCD` | UnitClass_DrawVXL_Barrels2 | `10042610` | Äquivalent: draw liest indizierte Voxel unbegrenzt |
| `73BD15` | UnitClass_DrawVXL_Turrets | `10042650` | Äquivalent: draw liest indizierte Voxel unbegrenzt |
| `73BD6A` | UnitClass_DrawVXL_Barrels3 | `10042630` | Äquivalent: draw liest indizierte Voxel unbegrenzt |
