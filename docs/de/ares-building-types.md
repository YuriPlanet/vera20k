---
layout: default
title: "Optionale Ares-Gebäudetypen: Trümmer, Garnisonen und Ingenieure"
lang: de
---

# Optionale Ares-Gebäudetypen: Trümmer`, `Garnisonen und Ingenieure <a id="optional-ares-building-types-rubble-garrisons-and-engineers"></a>

[English](../ares-building-types.md) · [简体中文](../zh-CN/ares-building-types.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini`, `Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Build einen Gebäudetyp in Schutt und Asche verwandeln, wenn er stirbt, und wieder zurück, wenn ein Ingenieur ihn wieder aufbaut, Garnisonen für Stadtkämpfe stimmen und ändern, was ein Ingenieur mit einem feindlichen Gebäude macht. Andere Spiele behalten die ursprüngliche Zerstörung (`BuildingClass::DestructionEffects @ 0x004415F0`), den Garnisonszugang (`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`) und die Pionierwaffen (`InfantryClass::What_Action_OnObject @ 0x0051E3B0`, `InfantryClass::PerCellProcess @ 0x00519630`).

```ini
[GAPOWR]                                ; rulesmd.ini BuildingType
Rubble.Destroyed=GAPOWR_R               ; the rubble it turns into (same foundation)
Rubble.Destroyed.Anim=FIRE3             ; played at its centre
Rubble.Destroyed.Owner=Default          ; Default, Invoker, Killer, Victim, Civilian,
                                        ;   Special, Neutral or Random
Rubble.Destroyed.Strength=0             ; 0: full; >0: capped; -100..-1: percent
Rubble.Destroyed.Remove=no              ; yes: leave nothing
EngineerRepairable=yes                  ; unset: Repairable=
IsPassable=no                           ; yes: Foots walk through its cells

[GAPOWR_R]
Rubble.Intact=GAPOWR                    ; what a friendly engineer rebuilds
Rubble.Intact.Strength=-1               ; the default: 1% of Strength

[CABHUT01]                              ; a garrisonable building
UC.PassThrough=50%                      ; a snapped shot hits an occupant instead
UC.FatalRate=10%                        ; ... who dies outright
UC.DamageMultiplier=100%                ; ... or takes this share of the damage
Bunker.Raidable=yes                     ; another house may garrison it while empty
CanBeOccupiedBy=E1,GGI                  ; empty: any Occupier=

[InvisibleLow]                          ; a projectile
SubjectToTrenches=no                    ; always passes through to the occupants

[General]
EngineerDamage=0.25                     ; 0 (default) bars entry above the capture level
EngineerAlwaysCaptureTech=yes
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_building_type.rs`: die BuildingTypeExt-Schlüssel, die pro Regeldurchlauf in der DLL-Befehl gelesen werden (Ares `1000DD40`; die Find-only-Typ-, Anim- und InfantryType-Leser `1000CA20`, `1000C9C0`, `1000ED90` gehören zur Regelregistrierung), die Trümmerfundamentprüfung von `CompleteInitialization` (`1000D380`) und die RulesExt-Ingenieurschlüssel (`LoadAfterTypeData 1002A800``). `SubjectToTrenches= wird mit dem Projektil (`rules/ares_bullet_type.rs`, BulletTypeExt `100193C0`) gelesen.
- `sim/ares_rubble.rs`: `SwitchRubble` (`1000F2B0`), die Zerstörungs-Hooks (`10017160` bei `0x441F12` vor SpawnSurvivors, `10017130` und `KickOutOfRubble 10012970` bei `0x441F2C` nach KillPassengers, beide von `combat::world_receiver`) und der Umbau des Ingenieurs (`100257A0`, Hook `0x519FAF`), der ihn unverbraucht aus dem neuen Gebäude wirft.
- `sim/world/world_orders.rs`: die Aktion des Ingenieurs über einem Trümmerfeld (`10025420`, Haken `0x51E635`), `EngineerRepairable` (`10014850`, Haken `0x51E4ED` und die Ankunft bei `0x519FAF`) und `GetEngineerEnterEnemyBuildingAction` (`10025220`) für die feindliche Aktion (Haken `0x51E5BB`, `0x51E5E1`) und den Ankunftsschaden (`0x519D9C`).
- `sim/ares_garrison.rs`: der Einzug des Bewohners (`10017060`, Haken `0x457D58`, innen `passenger::can_dock_occupier_garrison`), der Überfall auf das Gebäude eines anderen Hauses beim Betreten (`10017240`, Haken `0x52297F`) und dessen Rückkehr, sobald er leer ist (`evalRaidStatus 100136C0` nach `0x4581CD`, `0x458729` und einem Durchgangstreffer). Der überfallene Eigentümer wird gespeichert und mit dem Gebäude gehasht; `production::can_sell_building` lehnt ein überfallenes Gebäude ab (`10017200`, Hook `0x4494D2`).
- `sim/world/object_entry.rs` und `object_turn.rs`: `IsPassable` in der Infanterie und Einheit `Can_Enter_Cell` Gebäudewaffen (`10014D70`, Haken `0x51C4C8`; `10015100`, Haken `0x73F7B0`) und die Streuung des untätigen Infanteristen aus einem Gebäude (`10014DB0`, Haken `0x51BD4C`).
- `sim/combat/world_receiver.rs`: `DamageOccupants` (`10019AC0`) in den Ares-Effekten von `BulletClass_Detonate` (`100536E0`, Haken `0x46920B`), nur für Schnappschüsse, nach AttachEffect und vor der permanenten Gedankenkontrolle; ein Schuss, der durchgeht, wird kastriert.

## Nicht abgedeckt <a id="not-covered"></a>

- Ein Trümmerpaar mit unterschiedlichen Fundamenten stoppt Ares mit einem fatalen Fehler; VERA protokolliert es und löscht den Link.
- Der vernebelte Zellenarm von `EngineerRepairable` (`0x51FA82`) hat kein VERA-Gegenstück. Die Cursor „RepairTrench“ (`0x5E`) und „EngineerDamage“ (`0x57`) befinden sich in [ares-cursors.md](ares-cursors.md).
- Der TechnoExt des Bewohners `GarrisonedIn` (nur Ares-Gräben lesen es).
- `SolidHeight`, `SolidLevel`, `SubjectToBuildings` und `AlliedSolidTransparency` gehören zu den [line-of-fire chain](ares-line-of-fire.md).
- Die Verkaufs-, Capture-, Degrade- und Power-Tasten: Teil 2 unten.

## Teil 2: Verkaufs-, Rückgabe-, Eroberungs-, Macht- und KI-Schlüssel <a id="part-2-sale-return-capture-power-and-ai-keys"></a>

```ini
[GAPOWR]                                ; rulesmd.ini BuildingType
BuildupTime=0.1                         ; minutes; unset: [General] BuildupTime=
SellTime=0.05                           ; minutes; unset: the build-up's
Returnable=yes                          ; unset: [General] ReturnStructures=
LostEvaEvent=EVA_TechBuildingLost       ; the default; none: silent
Message.Capture=MSG:OilCaptured         ; CSF labels, printed for the player
Message.Lost=MSG:OilLost
Degrade.Amount=5                        ; unset: Degrade.AmountConsumer/Normal
Degrade.Percentage=50%                  ; unset: [General] Degrade.Percentage
AIBuildCounts=3,2,1                     ; per AI difficulty, hardest first
AIExtraCounts=1,1,0                     ; up to this many more, at random
AIBaseNormal=yes                        ; unset: the stock BaseNormal test

[GAREFN]                                ; artmd.ini, the type's Image=
DockUnloadCell=3,1                      ; the pad offset (default 3,1)
DockUnloadFacing=8                      ; 0..31 (default 8, east)

[Americans]                             ; a country
Degrades=no                             ; unset: not MultiplayPassive=

[Americans]                             ; a map house, as [Houses] names it
Degrades=yes                            ; unset: the country's answer

[General]
ReturnStructures=no
Degrade.Enabled=no
Degrade.Percentage=                     ; unset: ConditionYellow=
Degrade.AmountNormal=0
Degrade.AmountConsumer=1
TogglePowerAllowed=no
TogglePowerDelay=45

[IQ]
TogglePower=-1                          ; the IQ a computer needs to balance
```

- `rules/ares_building_type.rs` liest die BuildingTypeExt-Schlüssel (`1000DD40`, die Art-Schlüssel bis `1000FAE0` und `1000FBF0`) und die RulesExt-Schlüssel (`LoadBeforeTypeData 1002AB60`, `LoadAfterTypeData 1002A800`); `LostEvaEvent` bindet gegen EVAMD in `RuleSet::bind_type_eva_references` und das Land `Degrades` wird mit den anderen CountryExt-Schlüsseln (`1001C5D0`, geerbt von `1001BDC0`) in `native_processing.rs` gelesen. Das `Degrades=` eines Kartenhausabschnitts (HouseExt `10021A70`, Haken `0x50114D` am Ende von `HouseClass::Read_Scenario_INI`) wird vom Bootstrap des Szenariohauses gelesen und überschreibt das (`HouseState::ares_degrades`) des Landes.
- `rules/buildup_asset_catalog.rs`: `UpdateBuildupFrames` (`1000F450`, Hooks `0x45F2B4`, `0x465A48`, `0x45EAA5`) bewertet den Aufbau in Ares‘ Divide-First-Order von `BuildupTime` und den Verkauf von `SellTime`; `sim/building_construction.rs` startet jeden Körpermodus mit dieser Verkaufsrate, während die Mission „Verkaufen“ lautet (`100144E0`, Haken `0x447A63`).
- `sim/world/house_defeat.rs`: Blowup_All gibt ein Gebäude, das zuerst einem Passivhaus gehörte, an dieses zurück (`10024150`, Haken `0x4FC731`), tötet seine Bewohner, gibt es unangekündigt zurück, setzt es auf Bewachen zurück und deaktiviert ein `NeedsEngineer=`.
- `sim/world/world_orders.rs` und die `sound_dispatch`, `eva_producers` und `input::messages` der App: die `LostEvaEvent` eines erfassten Technikgebäudes und seine `Message.Lost`/`Message.Capture` Linien für den Spieler (`10013E40`, Haken `0x44840B`).
- `sim/ares_degrade.rs`: Leistungsabfall bei jedem `DamageDelay` (`100247A0`, Haken `0x4F8B08`); Die Abläufe des Timers werden vom Frame abgeleitet (der House-Konstruktor startet ihn bei Frame 0 und der Hook startet ihn bei jedem Ablauf neu).
- `sim/ares_toggle_power.rs`: Computer-Leistungsausgleich (`UpdateTogglePower 100228A0`, Hook `0x4F8440`) bis `GoOffline` und `GoOnline`.
- `sim/base_plan_generation.rs`: `AIBuildCounts`/`AIExtraCounts` Kopien in der AI-Build-Liste (`10023940`, Hook `0x505C95`).
- `ObjectType::base_reservation_writer_eligible`: `AIBaseNormal` entscheidet, ob die KI-Basisreservierung das Gebäude zählt (IsBaseNormal 10011810, Haken 0x440C08, 0x445A72, 0x456370).
- `sim/radio/receive.rs` und `sim/miner/refinery_dock.rs`: die Andockplattform bei `DockUnloadCell` (`10014540`, Haken `0x43CA80`) und die Vorderseite einer Einheit zum Andocken und Entladen bei (`GetDockUnloadFacing 10044C00`, Haken `0x7376D9`, `0x73DF66`); Mission_Unload vergleicht dann die Verkleidung genau und lässt einen mittelschwenkenden Turm durch.

`SlamSound` ersetzt `BuildingSlam` für den platzierten Typ (`app/match_runtime/sound_dispatch.rs`, `10010290`, Hook `0x4FB2FD`). `UnitSell`, `SecretLab.GenerateOnCapture`, `ReverseEngineersVictims`, `ProduceCashDisplay` und `AIInnerBase` werden (`ResidualBuildingTypeRules` in `rules/ares_building_type.rs` gelesen, und der RulesExt `UnitsUnsellable` mit den anderen `[General]` Schlüsseln (`AresGeneralRules`). `UnitSell`, `UnitsUnsellable`, `ReverseEngineersVictims` und `ProduceCashDisplay` werden verbraucht ([ares-reverse-engineering.md](ares-reverse-engineering.md)).

### Wird in Teil 2 nicht behandelt <a id="not-covered-in-part-2"></a>

- `SecretLab.GenerateOnCapture`: Teil der Überarbeitung des Ares Secret Lab (`SecretLab.PossibleBoons`, `UpdateSecretLab`), die VERA nicht portiert ([ares-reverse-engineering.md](ares-reverse-engineering.md)).
- `MassSelectable` (`10013CF0`, Haken `0x459C03`): Der Standardbandauswahltest bleibt bestehen.
- Die Standard-Sounds `[AudioVisual] GateUp`/`GateDown` von Mission_Open werden in einem Spiel gespielt, das nur Ares spielt, wobei die `GateUpSound`/`GateDownSound` des Typs zuerst (`sim::gate_runtime`, `10015670`/`100156B0`, Hooks `0x44E550`/`0x44E61E`); Bei anderen Spielen werden sie nicht gespielt.
- `ProduceCashDisplay` (`100117C0`) nutzt Ares' ersetzte ProduceCash-Auszahlung (`100146E0`, `10013D40`: Hooks `0x43FD2C`, `0x4482BD`, mit den Cash-Timern der Upgrades), portiert in `sim::credit_income`. Ein Upgrade startet seinen eigenen Timer für seine `ProduceCashDelay`, wenn es auf seinem Host (`10014490`, Hook `0x4409F4`) platziert wird, sodass es erst `ProduceCashDelay - 1` Frames später zahlt.
- `AIInnerBase` (`10023860`, Hook `0x506306`) wird verbraucht: Es wird der innere Basisschlüssel von `FindBaseBuildingSite` (`sim::ai_base_site`) ausgewählt.
- `IsBaseNormal`s pro Gebäude `NoBaseNormal` (eine `Deliver.BaseNormal=no` Lieferung) ist die der Superwaffenkette.
