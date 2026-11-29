---
layout: default
title: "Optionale Ares-Gebäude-, Haus-, Infanterie- und SWType-Haken"
lang: de
---

# Optionale Ares-Gebäude-, Haus-, Infanterie- und SWType-Haken <a id="optional-ares-building-house-infantry-and-swtype-hooks"></a>

[English](../ares-building-house-hooks.md) · [简体中文](../zh-CN/ares-building-house-hooks.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build benötigt diese Hooks, wenn das Spiel Ares ([Ares](ares.md)) spielt; Andere Spiele behalten alle unten genannten Aktienpfade bei. Diese Seite behandelt die Hooks von `Ext/Building/Hooks.cpp`, `Hooks.Foundation.cpp`, `Ext/House/*.cpp`, `Ext/HouseType/Hooks.cpp`, `Ext/Infantry/*.cpp` und `Ext/SWType/Hooks.cpp`. Die Tabelle am Ende gibt die Disposition jedes Einzelnen wieder; Hooks, die andere Seiten bereits beschreiben, werden als „früher portiert“ angezeigt.

```ini
[MyYard]                     ; BuildingType
MassSelectable=no            ; band boxes skip it (unset: the stock 1x1 UndeploysInto test)

[MyAnim]                     ; artmd.ini, an anim with MakeInfantry=
MakeInfantryOwner=victim     ; now also for the InfDeath table, virus, mutate and PlayAnimAt anims

[GlobalControls]
AllowBypassBuildLimit=no,no,yes  ; also lets a hard AI team ignore BuildLimit
AllowParallelAIQueues=no         ; a computer house builds in one factory per category at a time
```

## KI-Basispläne, Teams und Produktion <a id="ai-base-plans-teams-and-production"></a>

Der Basisplan kopiert die gesamte Prioritätenliste (0x505B58, 0x505C34) und füllt bei der Planung von Verteidigungen vor jeder Ziehung eine Liste mit weniger als vier Verteidigungsknoten auf (10023B30, 0x505CF1). Ein TaskForce-Eintrag ist in einer Fabrik nur zugelassen, solange `BuildLimit` seines Typs Platz für den gesamten Eintrag lässt, es sei denn, der Schwierigkeitsgrad `AllowBypassBuildLimit` ist festgelegt; andernfalls wird der Rekrutierungspfad (100240D0, 0x50965E) verwendet. Die Auswahl von Einheiten, Infanterie und Flugzeugen zieht `RandomRanged(0, 99)` gegen `FillEarliestTeamProbability` anstelle des Standardschwellenwerts `RandomRanged(0, 0x7FFFFFFE)` und der Harvester-Zweig vergleicht TechLevels mit Vorzeichen (HouseExt::GetTypeToProduce 100216A0, Hooks 0x4FEA60, 0x4FEEE0, 0x4FF210). Wut gegen ein `MultiplayPassive` Haus wird außerhalb von Kampagnen ignoriert (10023FB0, 0x504796). Das Warteschlangen-Update eines Bauhofs aktualisiert auch den Verteidigungsstreifen (10025100, 0x509140).

Das fertige Gebäude eines Spielers wartet auf eine angetriebene Fabrik. Sein Cameo-Auftritt zeigt „Bereit“ nur an, wenn sein `FindFactory(1, 1)` einen findet, andernfalls wird er als noch im Bau befindliches Objekt dargestellt (100251D0, 0x6A9822). Die Hotkeys der Registerkarten „Struktur“ und „Verteidigung“ fragen nach `FindFactory(0, 1)` (10025150, 10025130; 0x535DB6, 0x535E76), sodass sie nichts ohne einen platzieren. Ein Cameo-Klick fragt `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)` (10025170, 0x6AB312). Wenn nur Fabriken ohne Strom oder deaktiviert passen, endet der Klick ohne Abbruch und ohne EVA. Wenn überhaupt nichts passt, bedeutet dies, dass der Bestand aufgegeben wird und „nicht in der Lage ist, die Anforderungen zu erfüllen“.

Mit `AllowParallelAIQueues=no` beginnt ein Computerhaus mit der Produktion in jeweils einem Fabrikgebäude pro Kategorie (Gebäude, Infanterie, Fahrzeuge, Schiffe, Flugzeuge): Der erste, der es versucht, beansprucht den Platz des Hauses, auch wenn er zu schlecht zum Starten ist, und alle anderen warten (10024E00, 0x4502F4). Der Steckplatz wird freigegeben, wenn eine Einheit, ein Infanterist oder ein Flugzeug abreist (0x444119, 0x444131, 0x443CCA), wenn eine Fabrik ihr Produkt aufgibt (0x4CA07A) oder wenn das Gebäude entfernt wird (Ares' `AnnounceInvalidPointer`, 0x7258D0). Eine platzierte Struktur behält den Gebäudeplatz: Der Hook des Gebäudeausgangs (0x44531F) wird nie erreicht, da der Ausgang die Gebäudeauswahl des Hauses zu Beginn auf -1 setzt (0x444F3F) und der Vergleich vor dem Hook (0x44531B) dann fehlschlägt. Der Schlüssel ist standardmäßig auf „Ja“ eingestellt, wodurch die parallele Produktion auf Lager gehalten wird. Es handelt sich um dasselbe Tor, das Phobos verbietet, zu lesen ([phobos-parallel-ai-queues.md](phobos-parallel-ai-queues.md)), daher agieren die beiden nie in einem Spiel und teilen sich die Plätze des Hauses (`sim::ai_base_building`).

## Gebäude <a id="buildings"></a>

Eine FreeUnit ohne `Harvester=` startet auf Area_Guard (10014390, 0x446E9F). Der Auszubildende einer Waffenkammer nimmt den Ausgangsposten des Krankenhauses (10014100, 0x444D26) und ein Krankenhaus oder eine Waffenkammer auf Mission_Unload wirft seinen ersten Passagier raus (100145B0, 0x44D8A1). Ein EMP-Kraftwerk liefert keinen Strom (10014440, 0x44E855). GoOnline und GoOffline erinnern sich an den Schalter, der durch eine temporäre Freigabe wiederhergestellt wird, anstatt das Gebäude einzuschalten (0x452287, 0x452393, 0x452210). Ein nicht konstruiertes `NeedsEngineer=`-Gebäude gilt für seine Animationen als angetrieben (0x4467D6, 0x451A54, 0x454BF7). `MassSelectable` entscheidet über die Bandauswahl (10013CF0, 0x459C03). Eine `Deliver.BaseNormal=no`-Lieferung bietet keine eigene Basis-Adjazenz, bedient aber dennoch BuildOffAlly (10014890, 0x4A8FF5).

## Infanterie <a id="infantry"></a>

Die Animationen der InfDeath-Tabelle (InfantryExplode, FlamingInfantry, die Stromschlaganimation, InfantryHeadPop, InfantryNuked, InfantryBrute) benötigen SetMakeInfOwner ohne Aufrufer; InfantryVirus und InfantryMutate nehmen es mit dem Haus des Mörders auf, und eine `invoker`-Virusanimation verliert ihre Neuzuordnung (10025D20, 10025F50, 10025EB0). Die Paradrop- und NotHuman-Virusanimationen werden auf die gleiche Weise verwaltet und behalten, wenn ihr Typ kein `SpawnsParticle` (10025EF0) hat. TAction PlayAnimAt besitzt eine `MakeInfantry=` Animation im Haus des Auslösers (10025C20, 0x6E232E). Ein Rang, der die C4-Fähigkeit besitzt, pflanzt sich ein und betritt die Zelle des Zielgebäudes wie ein `C4=`-Typ (0x51A4D2, 0x51C325). In Panik geratene Infanterie geht am Strand oder auf dem Wasser nicht in Bauchlage (100256F0, 0x5201CC).

## Superwaffen <a id="superweapons"></a>

Ein Super, der nach Fire_SW (ClickFire abgelehnt) noch aufgeladen ist, alarmiert kein Computerhaus (10034C70, 0x4FAF2A). Der offensive SW-Zielscan der KI überspringt getarnte Objekte ohne deren Anziehung (10034C50, 0x50CFAA).

## Bereits gleichwertig <a id="already-equivalent"></a>

Benutzerdefinierte Fundamente nutzen bereits ihre gesamten Zellenlisten, die exakte Deduplizierung abgedeckter Zellen, ihre eigene Breite und Radarform sowie unbegrenzte Platzierungsvorschauen. Das Ländermenü hat keine Obergrenze von 0,9 und die Zufallsauswahl verwendet die Ares-Gewichte. eine fehlende Werft oder Basiseinheit wird behandelt; FindBuildable ist der bestehende Kandidatentest; Die zweite SuperWeapon-Animation ist erfolgreich und das Super-Update des Zerstörers stimmt überein. Kampagne GameOptions hält SuperWeapons an. Der Code zitiert jeden Hook.

## Reste <a id="residuals"></a>

- Die Speicher-Pips (0x44D755, 0x709B4E; ares-tiberium.md). Der Speicher selbst ist in `sim::ares_tiberium_storage` portiert.
- Doggie (0x51F628, 0x518CB3, 0x51ABD7, 0x5200C1), Besitzer von `DeathAnims=` (0x51849A), SW-Tor von Mission_Guard (0x449716) und der Ares-Nuke-Typ der Interkontinentalraketenkiste (0x6CEEB0): ruhend auf Einzelhandelsdaten.
- Präsentation und Eingabe: `Message.SilosNeeded` (0x4F8C23), der Money SW-Tooltip (0x6A932B), der Beobachterstreifen (0x6AA0CA, 0x6AA164), das amphibische Wassergeräusch (0x51D799) und der MakeInfantryOwner der Bullet-Animation außerhalb von Phobos (0x469C4E).
- GarrisonedIn (0x51DF38, 0x51DFFD, 0x518434).

## Hakentisch <a id="hook-table"></a>

Portiert: In dieser Kette portiert. Äquivalent: VERA verhält sich bereits so; Der Code zitiert den Hook. Nicht zutreffend: Es existiert kein VERA-Gegenstück. Von der 3.0-DLL entfernte Hooks werden nicht aufgeführt.

### Building/Hooks.cpp <a id="buildinghookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `43CA80` | BuildingClass_ReceivedRadioCommand_DockUnloadCell | `10014540` | früher portiert |
| `43FD2C` | BuildingClass_Update_ProduceCash | `100146E0` | portiert: `credit_income::produce_cash_step` |
| `44019D` | BuildingClass_Update_Battery | `10014690` | früher portiert |
| `4409F4` | BuildingClass_Put_ProduceCash | `10014490` | portiert: Der Cash-Timer des Upgrades beginnt bei „Put“ für sein `ProduceCashDelay` (`credit_income::ares_produce_cash_on_put`), dann werden die Fabrikpläne des Upgrades, das gesetzt wird, nach seinem eigenen Typ und Land, nicht nach dem Host (`try_install_building_upgrade`) |
| `440C08` | BuildingClass_Put_AIBaseNormal | `10014460` | früher portiert |
| `44266B` | BuildingClass_ReceiveDamage_Destroyed | `10014520` | portiert: Ein durch Schaden zerstörtes Gebäude läuft `building_death_announcement` nach DestructionEffects ([ares-warhead-residuals.md](ares-warhead-residuals.md)) |
| `444D26` | BuildingClass_KickOutUnit_ArmoryExitBug | `10014100` | portiert: Der Ausgang einer Waffenkammer nimmt den Krankenhausposten ein (`production_queue::ExitProducer`) |
| `445A72` | BuildingClass_Remove_AIBaseNormal | `10014580` | früher portiert |
| `4467D6` | BuildingClass_Place_NeedsEngineer | `100143C0` | portiert: unengineered NeedsEngineer zählt bei der Eröffnung als Powered (`anim_power_policy`) |
| `446E9F` | BuildingClass_Place_FreeUnit_Mission | `10014390` | portiert: Eine Nicht-Harvester-FreeUnit wird auf Area_Guard (`production_refinery`) | geboren
| `447A63` | BuildingClass_QueueImageAnim_Sell | `100144E0` | früher portiert |
| `4482BD` | BuildingClass_ChangeOwnership_ProduceCash | `10013D40` | portiert: `credit_income::produce_cash_on_owner_change` |
| `44840B` | BuildingClass_ChangeOwnership_Tech | `10013E40` | früher portiert |
| `44BB1B` | BuildingClass_Mi_Repair_Promote | `10014170` | nicht anwendbar: Null-Trainee-Wache des Armoury-Förderarms, den VERA nicht portiert |
| `44C844` | BuildingClass_MissionRepair_Reload | `10014190` | portiert: Reload-Timer pro Docker (BuildingExt DockReloadTimers) und TechnoType `ReloadRate` (`sim::docking::airfield_reload`); Ein Slot, den Ares nie geschrieben hat, lautet 0 |
| `44D4CA` | BuildingClass_Mi_Missile_NoReport | `10014130` | früher portiert |
| `44D755` | BuildingClass_GetPipFillLevel_Tiberium | `10013FD0` | Rest: Speicherpips (ares-tiberium.md) |
| `44D760` | BuildingClass_Destroyed_UnitLost | `10013F10` | portiert: Gebäude `EVA.Lost` (`combat::ares_building_lost_event`) |
| `44D8A1` | BuildingClass_UnloadPassengers_Unload | `100145B0` | portiert: Hospital/Armory Mission_Unload wirft den ersten Passagier raus (`building_missions::mission_unload`) |
| `44E855` | BuildingClass_PowerProduced_EMP | `10014440` | portiert: Eine EMP-Anlage gibt keinen Strom ab (`power_system`) |
| `4509B4` | BuildingClass_UpdateRepair_Funds | `10014630` | früher portiert |
| `451A54` | BuildingClass_PlayAnim_NeedsEngineer | `10014400` | portiert: Gleiches gilt für eine neue Slot-Animation (`building_art`) |
| `4521C8` | BuildingClass_Disable_Temporal_Factories | `10013FA0` | portiert: `ObjectSubstrate::set_building_online_for_temporal` stellt die Aktualisierung in die Warteschlange und wird vor dem Factory-Sweep ausgeführt (`Simulation::ares_refresh_temporal_factories`) |
| `452210` | BuildingClass_Enable_TogglePower | `10013FB0` | portiert: Eine vorübergehende Freigabe stellt es wieder her, anstatt den Latch auf | zu erzwingen
| `452218` | BuildingClass_Enable_Temporal_Factories | `10013FA0` | portiert: mit `4521C8`. LetGo (0x71ABC0) wird von ca. 15 Aufrufseiten ohne Regeln ausgeführt, sodass die Aktualisierung auf den Sweep wartet. Eine Warteschlangenreihenfolge dazwischen liest den alten Hold |
| `452287` | BuildingClass_GoOnline_TogglePower | `10014090` | portiert: GoOnline zeichnet TogglePower_HasPower (`building_power`) | auf
| `452393` | BuildingClass_GoOffline_TogglePower | `10014070` | portiert: GoOffline zeichnet es auf |
| `454BF7` | BuildingClass_UpdatePowered_NeedsEngineer | `100145F0` | portiert: dasselbe im Power-Update (`update_building_anim_power`) |
| `4555D5` | BuildingClass_IsPowerOnline_KeepOnline | `100140B0` | früher portiert |
| `456370` | BuildingClass_UnmarkBaseSpace_AIBaseNormal | `100145C0` | früher portiert |
| `459C03` | BuildingClass_CanBeSelectedNow_MassSelectable | `10013CF0` | portiert: `MassSelectable` Bandauswahl (`ObjectType::band_selectable`) |
| `4A8FF5` | MapClass_CanBuildingTypeBePlacedHere_Ignore | `10014890` | portiert: Eine NoBaseNormal-Lieferung bedient weiterhin BuildOffAlly (`is_within_build_area`) |
| `51E4ED` | InfantryClass_GetActionOnObject_EngineerRepairable | `10014850` | früher portiert |
| `51FA82` | InfantryClass_GetActionOnCell_EngineerRepairable | `10014810` | nicht anwendbar: der Fogged-Building-Arm von What_Action_OnCell (0x51F953..0x51FAAB) ist nicht portiert |
| `709B4E` | TechnoClass_DrawPipscale_SkipSkipTiberium | `100148B0` | Rest: Speicherpips (ares-tiberium.md) |
| `7376D9` | UnitClass_ReceivedRadioCommand_DockUnload_Facing | `10014970` | früher portiert |
| `73DF66` | UnitClass_Mi_Unload_DockUnload_Facing | `10014910` | früher portiert |

### Gebäude/Hooks.Foundation.cpp <a id="buildinghooksfoundationcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `45EC90` | BuildingTypeClass_GetFoundationWidth | `10015310` | Äquivalent: benutzerdefinierte Breite (`Foundation::dimensions`) |
| `45ECA0` | BuildingTypeClass_GetFoundationHeight | `100152D0` | früher portiert |
| `4A8C77` | DisplayClass_ProcessFoundation1_UnlimitBuffer | `10015340` | Äquivalent: kein fester Fundamentpuffer (`selection_overlay`) |
| `4A8DD7` | DisplayClass_ProcessFoundation2_UnlimitBuffer | `100153B0` | Äquivalent: kein fester Fundamentpuffer |
| `568411` | MapClass_AddContentAt_Foundation_P1 | `10015490` | Äquivalent: vollständige Stiftungsliste (`occupancy::hidden_diagonal_cells`) |
| `568565` | MapClass_AddContentAt_Foundation_OccupyHeight | `10015420` | Äquivalent: exakte Deduplizierung abgedeckter Zellen (`hidden_diagonal_cells`) |
| `568841` | MapClass_RemoveContentAt_Foundation_P1 | `10015520` | Äquivalent: vollständige Fundamentliste bei Entfernung |
| `568997` | MapClass_RemoveContentAt_Foundation_OccupyHeight | `100154B0` | Äquivalent: genaue Deduplizierung, signierter Schutz beim Entfernen (`decrement_guarded`) |
| `6563B0` | RadarClass_UpdateFoundationShapes_Custom | `10015580` | Äquivalent: gleich (`radar_foundation_brush`) |
| `656584` | RadarClass_GetFoundationShape | `10015540` | Äquivalent: benutzerdefinierte Radarform aus Breite/Höhe (`radar_foundation_brush`) |
| `6D50FB` | sub_6D5030_CustomFoundation | `100155C0` | früher portiert |
| `6D5573` | sub_6D5030_CustomFoundation | `100155C0` | früher portiert |

### Haus/Hooks.BasePlan.cpp <a id="househooksbaseplancpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `4F65BF` | HouseClass_CanAffordBase | `10023840` | Äquivalent: Es wird keine Basiseinheit behandelt (`ai_build_need`) |
| `5051E0` | HouseClass_FirstBuildableFromArray | `100238E0` | Äquivalent: FindBuildable = `candidate_allowed` (`ai_buildable`) |
| `5054B0` | HouseClass_GenerateAIBuildList_EnsureSanity | `10023AF0` | Nicht anwendbar: Nur Sanity-Protokoll des Basisplans |
| `5055D8` | HouseClass_GenerateAIBuildList_SWAllowed | `10023B90` | Äquivalent: Kampagne GameOptions behält SuperWaffen an (`base_plan_generation`) |
| `505B58` | HouseClass_GenerateAIBuildList_SkipManualCopy | `10023BD0` | portiert: Kopie der gesamten Liste (`recalc_base_plan`) |
| `505C34` | HouseClass_GenerateAIBuildList_FullAutoCopy | `10023B10` | portiert: Kopie der gesamten Liste von Index 0 |
| `505C95` | HouseClass_GenerateAIBuildList_CountExtra | `10023940` | früher portiert |
| `505CF1` | HouseClass_GenerateAIBuildList_PadWithN1 | `10023B30` | portiert: kurze Pläne, gepolstert mit Verteidigungsknoten, kein Unentschieden |
| `50610E` | HouseClass_FindPositionForBuilding_FixShipyard | `100238A0` | Äquivalent: Keine Werft antwortet auf die leere Zelle (`naval_base_placement`) |
| `506306` | HouseClass_FindPlaceToBuild_Evaluate | `10023860` | portiert: `AIInnerBase` wählt den inneren Basisschlüssel aus (`ai_base_site::SiteKey::InnerBase`) |
| `5D705E` | MPGameMode_SpawnBaseUnit_BaseUnit | `10023C80` | Äquivalent: Keine Basiseinheit überspringt den Bau (`scenario_bootstrap`) |
| `688B37` | MPGameModeClass_CreateStartingUnits_B | `10023BF0` | nicht anwendbar: Generate_Random_Units läuft nur ohne Spielmodusobjekt (0x686937); VERA startet Scharmützelhäuser über den Modus |

### Haus/Hooks.cpp <a id="househookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `441B30` | BuildingClass_Destroy_Refinery | `10023DA0` | portiert: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4F62FF` | HouseClass_CTOR_FixNameOverflow | `10023FF0` | Äquivalent: kein fester UIName-Puffer (`HouseUiName`) |
| `4F645F` | HouseClass_CTOR_FixSideIndices | `10024030` | Äquivalent: Häuser vertreten die Seite ihres Landes für jeden Index (`resolve_house_side_index`); Kartenhäuser nehmen es erneut in ReadINI (0x500B40) | auf
| `4F7870` | HouseClass_CanBuild | `10024090` | früher portiert |
| `4F8440` | HouseClass_Update_TogglePower | `10024B40` | früher portiert |
| `4F8B08` | HouseClass_Update_DamageDelay | `100247A0` | früher portiert |
| `4F8C23` | HouseClass_Update_SilosNeededEVA | `10024AE0` | portiert: die EVA-Leitung (`sim::house_eva`); Rest: der `Message.SilosNeeded` Text (Präsentation) |
| `4F8EBD` | HouseClass_Update_HasBeenDefeated | `10024990` | früher portiert |
| `4F9610` | HouseClass_GiveTiberium_Storage | `10024290` | portiert: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4FC731` | HouseClass_DestroyAll_ReturnStructures | `10024150` | früher portiert |
| `4FF563` | HouseClass_RegisterTechnoLoss_StatCounters_KeepAlive | `100245D0` | früher portiert |
| `4FF71B` | HouseClass_RegisterTechnoGain_StatCounters_KeepAlive | `10024580` | früher portiert |
| `500CC5` | HouseClass_InitFromINI_FixBufferLimits | `10024480` | früher portiert |
| `504796` | HouseClass_AddAnger_MultiplayPassive | `10023FB0` | portiert: keine Wut gegen ein MultiplayPassivhaus außerhalb einer Kampagne (`update_anger_nodes`) |
| `505360` | HouseClass_PrerequisitesForTechnoTypeAreListed | `10024520` | früher portiert |
| `508C7F` | HouseClass_UpdatePower_Auxiliary | `10024650` | früher portiert |
| `508D32` | HouseClass_UpdatePower_LocalDrain1 | `10024690` | früher portiert |
| `508D4A` | HouseClass_UpdatePower_LocalDrain2 | `10024760` | früher portiert |
| `508E66` | HouseClass_UpdateRadar_Battery | `10024780` | früher portiert |
| `508EBC` | HouseClass_Radar_Update_CheckEligible | `10024550` | früher portiert |
| `508F91` | HouseClass_SpySat_Update_CheckEligible | `10024620` | früher portiert |
| `50965E` | HouseClass_CanInstantiateTeam | `100240D0` | portiert: Eine Factory lässt einen TaskForce-Eintrag nur innerhalb von BuildLimit zu, es sei denn, AllowBypassBuildLimit (`ai_team_creation`) |
| `522D75` | InfantryClass_Slave_UnloadAt_Storage | `10024B60` | portiert: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `73E4A2` | UnitClass_Mi_Unload_Storage | `10024BC0` | portiert: `sim::ares_tiberium_storage` (ares-tiberium.md) |

### Haus/Haken.100.cpp <a id="househooks100cpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `4FEA60` | HouseClass_AI_UnitProduction | `10023410` | portiert: Harvester-Zweig mit signiertem TechLevel, dann GetTypeToProduces `RandomRanged(0, 99)` (`ai_unit_choice`) |
| `4FEEE0` | HouseClass_AI_InfantryProduction | `100233B0` | portiert: GetTypeToProduce draw (`ai_unit_choice::pick`) |
| `4FF210` | HouseClass_AI_AircraftProduction | `10023350` | portiert: GetTypeToProduce draw |

### House/Hooks.Queue.cpp <a id="househooksqueuecpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `443CCA` | BuildingClass_KickOutUnit_AircraftType | `10024D60` | portiert: gibt den Flugzeugslot frei (`production_queue::exit_produced_object`) |
| `444119` | BuildingClass_KickOutUnit_UnitType | `10024DC0` | portiert: gibt den Fahrzeug- oder Schiffsplatz durch das eigene `Naval=` (gleich) der Einheit frei |
| `444131` | BuildingClass_KickOutUnit_InfantryType | `10024DA0` | portiert: gibt den Infanterie-Slot frei (gleich) |
| `44531F` | BuildingClass_KickOutUnit_BuildingType | `10024D80` | nicht anwendbar: nicht erreichbar, der Exit setzt die Auswahl, die der 0x44531B-Vergleich liest, auf -1 bei 0x444F3F |
| `4502F4` | BuildingClass_Update_Factory | `10024E00` | portiert: serielle AI-Warteschlangen unter `AllowParallelAIQueues=no` (`factory_ai::parallel_start_allowed`, `RuleSet::serial_ai_queues_act`) |
| `4CA07A` | FactoryClass_AbandonProduction | `10024EE0` | portiert: Das verlassene Produkt einer beliebigen Fabrik gibt seinen Platz frei (`factory_lifecycle::settle_abandoned`) |
| `509140` | HouseClass_Update_Factories_Queues | `10025100` | portiert: Das BuildingType-Update aktualisiert auch die Kampf-(Verteidigungs-)Warteschlange (`update_factory_queue`); Das Flag zum Neuzeichnen der Seitenleiste ist Präsentation |
| `50B370` | HouseClass_ShouldDisableCameo | `10024F80` | portiert: ersetzt CheckBuildLimit für jeden Aufrufer (BuildLimitRemaining abzüglich der Warteschlange, das gehaltene Objekt wird einmal gezählt, das AirportBound-Limit geht weiter zu BuildLimit, einer verwendbaren Factory) |
| `535DB6` | SetStructureTabCommandClass_Execute_Power | `10025150` | portiert: Der Struktur-Tab-Hotkey fragt nach einer eingeschalteten Fabrik (`dispatch::ready_tab_factory`) |
| `535E76` | SetDefenseTabCommandClass_Execute_Power | `10025130` | portiert: Der Verteidigungs-Tab-Hotkey fragt nach einer eingeschalteten Fabrik (`dispatch::ready_tab_factory`) |
| `6A9822` | StripClass_Draw_Power | `100251D0` | portiert: Ein fertiges Gebäude wird nur dann als „Bereit“ angezeigt, wenn `FindFactory(1, 1)` eine Fabrik mit Stromversorgung findet (`SidebarProjectionState::factory_statuses`) |
| `6AB312` | SidebarClass_ProcessCameoClick_Power | `10025170` | portiert: Der Cameo-Klick fragt `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)` und endet lautlos mit nur stromlosen Fabriken (`dispatch::ready_cameo_factory`, `production::ares_object_factory`) |

### House/Hooks.Academy.cpp <a id="househooksacademycpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `413FD2` | AircraftClass_Init_Academy | `10023600` | früher portiert |
| `442D1B` | BuildingClass_Init_Academy | `100236D0` | früher portiert |
| `445905` | BuildingClass_Remove_Academy | `10023690` | früher portiert |
| `446366` | BuildingClass_Place_Academy | `10023750` | früher portiert |
| `448AB2` | BuildingClass_ChangeOwnership_Remove_Academy | `10023690` | früher portiert |
| `4491D5` | BuildingClass_ChangeOwnership_Add_Academy | `10023650` | früher portiert |
| `517D51` | InfantryClass_Init_Academy | `10023790` | früher portiert |
| `735678` | UnitClass_Init_Academy | `100237C0` | früher portiert |
| `74689B` | UnitClass_Init_Academy | `100237C0` | früher portiert |

### House/Hooks.Firewall.cpp <a id="househooksfirewallcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `6FF008` | TechnoClass_Fire_FSW | `10024C00` | früher portiert (Firestorm-Kette) |
| `6FF860` | TechnoClass_Fire_FSW | `10024C00` | früher portiert (Firestorm-Kette) |

### Haus/Körper.cpp <a id="housebodycpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `4F6532` | HouseClass_CTOR | `100230E0` | nicht anwendbar: HouseExt-Zuweisung; Ares House State lebt in `HouseState` |
| `4F7371` | HouseClass_DTOR | `10023100` | nicht anwendbar: HouseExt-Release |
| `50114D` | HouseClass_InitFromINI | `10023140` | portiert: `Degrades=` (`HouseState::read_ares_degrades`) eines Kartenhausabschnitts, der die Länder im Degrade-Update überschreibt |
| `503040` | HouseClass_SaveLoad_Prefix | `10023230` | nicht anwendbar: ExtMap-Stream-Präfix; VERA serialisiert `HouseState` |
| `504069` | HouseClass_Load_Suffix | `10023160` | nicht anwendbar: ExtMap-Ladesuffix |
| `504080` | HouseClass_SaveLoad_Prefix | `10023230` | nicht anwendbar: ExtMap-Stream-Präfix |
| `5046DE` | HouseClass_Save_Suffix | `10023270` | nicht anwendbar: ExtMap-Speichersuffix |

### HouseType/Hooks.cpp <a id="housetypehookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `48DA3B` | sub_48D1E0_PlayTaunt | `1001E400` | früher portiert (File.Taunt) |
| `4E3562` | Game_GetFlagSurface | `1001DCE0` | früher portiert |
| `4E3792` | HExt_Unlimit1 | `1001DD70` | Äquivalent: Das Ländermenü hat keine 0..9-Kappe (`country_choices`) |
| `4E38D8` | LoadPlayerCountryString | `1001DF10` | Äquivalent: `MenuText.Status` (Länderpräsentation) |
| `4E3A6A` | hWnd_PopulateWithCountryNames | `1001E2C0` | früher portiert |
| `4E3A9C` | HExt_Unlimit2 | `1001DD80` | Äquivalent: keine Obergrenze |
| `4E3F31` | HExt_Unlimit3 | `1001DD90` | Äquivalent: keine Obergrenze |
| `4E412C` | HExt_Unlimit4 | `1001DDA0` | Äquivalent: keine Obergrenze |
| `4E41A7` | HExt_Unlimit5 | `1001DDB0` | Äquivalent: keine Obergrenze |
| `4FE782` | HouseClass_AI_BaseConstructionUpdate_PickPowerplant | `1001DDC0` | früher portiert |
| `536438` | TauntCommandClass_Execute | `1001E290` | früher portiert (Länderpräsentation: File.Taunt) |
| `553412` | LoadProgressMgr_Draw_LSFile | `1001DFD0` | früher portiert |
| `5536DA` | LoadProgressMgr_Draw_LSName | `1001E010` | früher portiert |
| `553A05` | LoadProgressMgr_Draw_LSSpecialName | `1001E070` | früher portiert |
| `553D06` | LoadProgressMgr_Draw_LSBrief | `1001DF70` | früher portiert |
| `69B670` | HTExt_PickRandom_AI | `1001DD30` | Äquivalent: gewichtetes KI-Zufallsland |
| `69B774` | HTExt_PickRandom_Human | `1001DD50` | Äquivalent: gewichtetes menschliches Zufallsland (`skirmish_session`) |
| `6AA0CA` | StripClass_Draw_DrawObserverBackground | `1001E160` | Rest: Beobachterstreifenkunst (ares-country-presentation.md: nur Archivbilder) |
| `6AA164` | StripClass_Draw_DrawObserverFlag | `1001E1E0` | Rest: Beobachterstreifenflagge (gleich) |
| `72B690` | LoadScreenPal_Load | `1001E0E0` | früher portiert |
| `752B70` | PlayTaunt | `1001E130` | früher portiert (File.Taunt) |

### Infanterie/Hooks.MakeInf.cpp <a id="infantryhooksmakeinfcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `469C4E` | BulletClass_DetonateAt_DamageAnimSelected | `10025C90` | Rest: Kugelschadensanim MakeInfantryOwner außerhalb von Phobos (ruhend: keine Einzelhandels-AnimList-Animation hat MakeInfantry); sein -15 ZAdjust entspricht Explosion_Z_Adjust |
| `5183DE` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | portiert: Paradrop InfantryVirus-Besitzer, ohne SpawnsParticle gehalten (`emit_inline_virus_particle`) |
| `51849A` | InfantryClass_ReceiveDamage_DeathAnim | `10025D60` | Rest: `DeathAnims=` Besitzer: Der Stock DeathAnims-Sprung ist nicht portiert (ruht im Einzelhandel) |
| `518575` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | portiert: NotHuman InfantryVirus-Besitzer, gleich |
| `5185C8` | InfantryClass_ReceiveDamage_InfDeath | `10025DE0` | früher portiert |
| `518698` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: InfantryExplode-Besitzer (`InfantryDeathPostlude::commit`) |
| `5186F2` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: FlamingInfantry-Besitzer |
| `518755` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: Stromschlag-Animationsbesitzer |
| `5187BB` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: InfantryHeadPop-Besitzer |
| `518821` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: InfantryNuked Besitzer |
| `51887B` | InfantryClass_ReceiveDamage_InfantryVirus2 | `10025F50` | portiert: InfantryVirus-Besitzer; Ein Aufrufertyp löscht das Konvertieren |
| `518A96` | InfantryClass_ReceiveDamage_InfantryMutate | `10025EB0` | portiert: InfantryMutate-Besitzer von MakeInfantryOwner |
| `518B93` | InfantryClass_ReceiveDamage_Anims | `10025D20` | portiert: InfantryBrute Besitzer |
| `6E232E` | ActionClass_PlayAnimAt | `10025C20` | portiert: TAction PlayAnimAt MakeInfantry Besitzer (`trigger_play_anim_at_waypoint`) |

### Infanterie/Hooks.cpp <a id="infantryhookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `518434` | InfantryClass_ReceiveDamage_SkipDeathAnim | `10025640` | Restwert: Ein in einer Garnison stationierter Infanterist überspringt seine Todesanimation (GarrisonedIn wird nicht beibehalten) |
| `519D9C` | InfantryClass_UpdatePosition_MultiEngineer | `10025880` | früher portiert |
| `519FAF` | InfantryClass_UpdatePosition_EngineerRepairsFriendly | `100257A0` | früher portiert |
| `51A4D2` | InfantryClass_UpdatePosition_C4Ability | `10025730` | portiert: ein C4-Fähigkeitsrang Pflanzen (`c4_plant`) |
| `51C325` | InfantryClass_IsCellOccupied_C4Ability | `10025580` | portiert: Ein C4-Fähigkeitsrang betritt eine Gebäudezelle auf Sabotage (`object_entry`) |
| `51D799` | InfantryClass_PlayAnim_WaterSound | `100255F0` | Rest: Wassergeräusch nur für AmphibiousDestroyer außerhalb von Transporten (Audio) |
| `51DF38` | InfantryClass_Remove | `10025660` | Rest: GarrisonedIn-Veröffentlichung auf Limbo (Rückzeiger nur für Ares-Garnisonen; VERA-Garnisonen besitzen ihre Besatzungsliste) |
| `51DFFD` | InfantryClass_Put | `10025620` | Rest: GarrisonedIn-Veröffentlichung auf Unlimbo (gleich) |
| `51E5BB` | InfantryClass_GetActionOnObject_MultiEngineerA | `10025540` | früher portiert |
| `51E5E1` | InfantryClass_GetActionOnObject_MultiEngineerB | `10025550` | früher portiert |
| `51E635` | InfantryClass_GetActionOnObject_EngineerOverFriendlyBuilding | `10025420` | früher portiert |
| `51EB48` | InfantryClass_GetActionOnObject_IvanGrinder | `100254B0` | portiert: Ein Crazy Ivan über einen verbündeten Grinder antwortet auf Grind (Mission Eaten), es sei denn, die Force-Fire-Taste ist gedrückt (`context_order::ares_ivan_grinds`) |
| `5201CC` | InfantryClass_UpdatePanic_ProneWater | `100256F0` | portiert: keine Panikneigung am Strand/Wasser (`infantry_fear_turn`) |

### Infanterie/Hooks.Doggie.cpp <a id="infantryhooksdoggiecpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `518CB3` | InfantryClass_ReceiveDamage_Doggie | `10025AD0` | Rest: Hundepanik bei Verletzung (ruhend) |
| `51ABD7` | InfantryClass_SetDestination_Doggie | `10025B00` | Rest: Doggie steht auf, um sich zu bewegen (ruhend) |
| `51F628` | InfantryClass_Guard_Doggie | `10025960` | Rest: Hundesitz auf Tiberium (ruhend: kein Einzelhandel `Doggie=yes`) |
| `5200C1` | InfantryClass_UpdatePanic_Doggie | `10025B50` | Rest: Hundepanik auf Tiberium (ruhend) |

### Infanterie/Haken.Saboteur.cpp <a id="infantryhookssaboteurcpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `519FF8` | InfantryClass_UpdatePosition_Saboteur | `100260D0` | früher portiert |
| `51B2CB` | InfantryClass_SetTarget_Saboteur | `10026080` | früher portiert |
| `51EE6B` | InfantryClass_GetActionOnObject_Saboteur | `10025FC0` | früher portiert |
| `7004AD` | TechnoClass_GetActionOnObject_Saboteur | `100261F0` | früher portiert |

### SWType/Hooks.cpp <a id="swtypehookscpp"></a>

| Haken | Name | Ares.dll | Disposition |
|---|---|---|---|
| `43BE50` | BuildingClass_DTOR_HasAnySW | `10034980` | Äquivalent: Die Update_Owned_Supers des Destruktors verwenden bereits `provided_supers` (`world::lifecycle`) |
| `4463F0` | BuildingClass_Place_SuperWeaponAnimsA | `10034A60` | früher portiert |
| `44656D` | BuildingClass_Place_SuperWeaponAnimsB | `10034AE0` | Äquivalent: überspringt die zweite Standardschleife (`open_super_weapon_anims`) |
| `4468F4` | BuildingClass_Place_AnnounceSW | `100349D0` | früher portiert |
| `449716` | BuildingClass_Mi_Guard_HasFirstSW | `100349B0` | Rest: Das SuperWeapon-Tor von Mission_Guard ist nicht portiert (inaktiv: kein bewaffnetes SW-Gebäude im Einzelhandel) |
| `450F9E` | BuildingClass_ProcessAnims_SuperWeaponsA | `10034AF0` | früher portiert |
| `451132` | BuildingClass_ProcessAnims_SuperWeaponsB | `10034B60` | Äquivalent: überspringt den zweiten Durchgang der Aktie |
| `457630` | BuildingClass_SWAvailable | `10034BB0` | früher portiert |
| `457690` | BuildingClass_SW2Available | `10034B70` | früher portiert |
| `4AC20C` | DisplayClass_LeftMouseButtonUp | `10034BF0` | portiert: Wenn die Ares-Superwaffen eingeschaltet sind, benennt eine Ares-Aktion den bewaffneten Typ, eine Standardaktion benennt ihn nur, wenn es sich um `Action=` des bewaffneten Typs handelt, und alles andere benennt keinen (`commands::special_place_type`) |
| `4F9004` | HouseClass_Update_TrySWFire | `10034CD0` | früher portiert |
| `4FAE72` | HouseClass_SWFire_PreDependent | `10034C90` | früher portiert |
| `4FAF2A` | HouseClass_SWDefendAgainst_Aborted | `10034C70` | portiert: ein noch aufgeladener Super alarmiert kein Haus (`superweapon::fire`) |
| `50CFAA` | HouseClass_PickOffensiveSWTarget | `10034C50` | portiert: Ein getarntes Rallye-Ziel wird ohne seine Anziehung übersprungen (`ai_fire::pick_best_rally_target`) |
| `653B3A` | RadarClass_GetMouseAction_CustomSWAction | `10034D00` | früher portiert |
| `6A932B` | StripClass_GetTip_MoneySW | `10034F80` | Rest: Money SW Tooltip-Text (Präsentation) |
| `6A99B7` | StripClass_Draw_SuperDarken | `10034EF0` | früher portiert |
| `6AAEDF` | SidebarClass_ProcessCameoClick_SuperWeapons | `10034DA0` | früher portiert |
| `6AAF9D` | SidebarClass_ProcessCameoClick_SelectTarget | `10034D60` | früher portiert |
| `6CB4D0` | SuperClass_SetOnHold | `10035750` | früher portiert |
| `6CB70C` | SuperClass_Grant_InitialReady | `100354E0` | früher portiert |
| `6CB7B0` | SuperClass_Lose | `10035610` | früher portiert |
| `6CB920` | SuperClass_ClickFire | `10035130` | früher portiert |
| `6CBCDE` | SuperClass_Update_Animation | `10035870` | früher portiert |
| `6CBD6B` | SuperClass_Update_DrainMoney | `100358A0` | früher portiert |
| `6CBD86` | SuperClass_Progress_Charged | `10035730` | früher portiert |
| `6CBDD7` | SuperClass_AnnounceReady | `100350D0` | früher portiert |
| `6CBF5B` | SuperClass_GetCameoChargeStage_ChargeDrainRatio | `10035420` | früher portiert |
| `6CC053` | SuperClass_GetCameoChargeStage_FixFullyCharged | `100354C0` | früher portiert |
| `6CC0EA` | SuperClass_AnnounceQuantity | `10035070` | früher portiert |
| `6CC2B0` | SuperClass_NameReadiness | `100356A0` | früher portiert |
| `6CC390` | SuperClass_Launch | `100355C0` | früher portiert |
| `6CEE96` | SuperWeaponTypeClass_FindIndex | `10035A20` | Äquivalent: Benutzerdefinierte SW `Type=` Namen werden im SuperWeaponType-Reader | aufgelöst
| `6CEEB0` | SuperWeaponTypeClass_FindFirstOfAction | `100359A0` | Rest: Die Interkontinentalraketenkiste nimmt auch einen Ares-Nuke-Typ-SW auf (ruhend: Einzelhandels-NukeSpecial hat Action=Nuke) |
| `6CEF84` | SuperWeaponTypeClass_GetAction | `10035A40` | früher portiert |
| `6D49D1` | TacticalClass_Draw_TimerVisibility | `10035A80` | portiert: `SW.TimerVisibility` (`AresSuperWeaponPresentation`) durch IsTimerVisible `10032E80` (`sim::superweapon::ares_timer_visible`), gefragt vor den Timer-Leitungen (`app/presentation/super_timers.rs`) |
