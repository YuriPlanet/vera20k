---
layout: default
title: "可选的Ares建筑类型：瓦砾、驻军和工程师"
lang: zh-CN
---

# 可选的Ares建筑类型：瓦砾、驻军和工程师 <a id="optional-ares-building-types-rubble-garrisons-and-engineers"></a>

[English](../ares-building-types.md) · **简体中文** · [Deutsch](../de/ares-building-types.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个构建都会让建筑类型在死亡时变成废墟，并在工程师重建它时返回，调整城市战斗的驻军，并改变工程师对敌对建筑的操作。其他游戏保留了原来的破坏（`BuildingClass::DestructionEffects @ 0x004415F0`），驻军入场（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`）和工程兵种（`InfantryClass::What_Action_OnObject @ 0x0051E3B0`，`InfantryClass::PerCellProcess @ 0x00519630`）。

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

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_building_type.rs`：BuildingTypeExt 键，按 DLL 顺序传递的规则读取（Ares `1000DD40`；仅限查找类型、anim 和 InfantryType 读取器 `1000CA20`、`1000C9C0`、`1000ED90` 属于规则注册表）、`CompleteInitialization` (`1000D380`) 的瓦砾基础检查和 RulesExt 工程师键 (`LoadAfterTypeData 1002A800`)。 `SubjectToTrenches=` 使用射弹读取（`rules/ares_bullet_type.rs`、BulletTypeExt `100193C0`）。
- `sim/ares_rubble.rs`：`SwitchRubble`（`1000F2B0`），破坏钩子（`10017160`在SpawnSurvivors之前`0x441F12`，`10017130`和`KickOutOfRubble 10012970`在`0x441F2C`之后KillPassengers，都来自`combat::world_receiver`）和工程师的重建（`100257A0`，钩子`0x519FAF`），这让他被踢出了未花完的新大楼。
- `sim/world/world_orders.rs`：工程师对瓦砾的行动（`10025420`，钩子`0x51E635`），`EngineerRepairable`（`10014850`，钩子`0x51E4ED`，到达`0x519FAF`），以及`GetEngineerEnterEnemyBuildingAction`（`10025220`）敌对行动（钩子`0x51E5BB`，`0x51E5E1`）和到达损坏（`0x519D9C`）。
- `sim/ares_garrison.rs`：占领者入场（`10017060`，钩`0x457D58`，`passenger::can_dock_occupier_garrison`内），进入时袭击另一栋房屋的建筑物（`10017240`，钩`0x52297F`）及其在空后返回（`evalRaidStatus 100136C0`在`0x4581CD`，`0x458729`之后和穿越命中）。被突袭的业主被拯救并与建筑物一起散列； `production::can_sell_building` 拒绝袭击建筑物（`10017200`，钩`0x4494D2`）。
- `sim/world/object_entry.rs`和`object_turn.rs`：`IsPassable`在步兵和单位`Can_Enter_Cell`建筑兵种（`10014D70`，钩子`0x51C4C8`；`10015100`，钩子`0x73F7B0`）和闲置步兵从建筑物中分散（`10014DB0`，钩子`0x51BD4C`）。
- `sim/combat/world_receiver.rs`：`BulletClass_Detonate`的Ares效果中的`DamageOccupants`（`10019AC0`）（`100536E0`，钩`0x46920B`），仅用于快照，在AttachEffect之后和永久精神控制之前；穿过的子弹就被中和了。

## 未涵盖 <a id="not-covered"></a>

- 一对具有不同基础的瓦砾阻止了Ares，导致了致命的错误； VERA 记录它并删除链接。
- `EngineerRepairable` (`0x51FA82`) 的雾状建筑细胞臂没有 VERA 对应物。 RepairTrench (`0x5E`) 和 EngineerDamage (`0x57`) 光标位于 [ares-cursors.md](ares-cursors.md) 中。
- 居住者的TechnoExt `GarrisonedIn`（只有Ares战壕可以读取）。
- `SolidHeight`、`SolidLevel`、`SubjectToBuildings` 和`AlliedSolidTransparency` 属于[line-of-fire chain](ares-line-of-fire.md)。
- 销售、捕获、降级和电源键：下面的第 2 部分。

## 第 2 部分：销售、退货、捕获、电源和 AI 密钥 <a id="part-2-sale-return-capture-power-and-ai-keys"></a>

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

- `rules/ares_building_type.rs` 读取 BuildingTypeExt 键（`1000DD40`、艺术键通过 `1000FAE0` 和 `1000FBF0`）和 RulesExt 键（`LoadBeforeTypeData 1002AB60`、`LoadAfterTypeData 1002A800`）； `LostEvaEvent` 与`RuleSet::bind_type_eva_references` 中的EVAMD 绑定，并且国家/地区`Degrades` 与`native_processing.rs` 中的其他CountryExt 键（`1001C5D0`，由`1001BDC0` 继承）一起读取。地图房屋部分的 `Degrades=`（HouseExt `10021A70`，`HouseClass::Read_Scenario_INI` 末尾的钩子 `0x50114D`）由场景房屋引导程序读取并覆盖国家/地区的 (`HouseState::ares_degrades`)。
- `rules/buildup_asset_catalog.rs`：`UpdateBuildupFrames`（`1000F450`，钩子`0x45F2B4`，`0x465A48`，`0x45EAA5`）对来自`BuildupTime`的Ares的除法优先顺序的积累和来自`SellTime`的销售进行评级；当任务正在销售时`sim/building_construction.rs`以该销售率启动任何身体模式（`100144E0`，钩`0x447A63`）。
- `sim/world/house_defeat.rs`：Blowup_All 将一栋最初由被动式房屋拥有的建筑物归还给它（`10024150`，钩`0x4FC731`），杀死其中的居住者，在未经通知的情况下将其归还，将其重置为守卫并禁用`NeedsEngineer=` 的建筑物。
- `sim/world/world_orders.rs` 和应用程序的 `sound_dispatch`、`eva_producers` 和 `input::messages`：为玩家捕获的科技建筑的 `LostEvaEvent` 及其 `Message.Lost`/`Message.Capture` 线路（`10013E40`、钩子 `0x44840B`）。
- `sim/ares_degrade.rs`：每个`DamageDelay`（`100247A0`，钩`0x4F8B08`）上的低功耗降级；计时器的到期时间源自帧（House 构造函数在第 0 帧处启动它，并且钩子在每次到期时重新启动它）。
- `sim/ares_toggle_power.rs`：通过`GoOffline` 和`GoOnline` 进行计算机功率平衡（`UpdateTogglePower 100228A0`、钩`0x4F8440`）。
- `sim/base_plan_generation.rs`：`AIBuildCounts`/`AIExtraCounts`复制到AI构建列表中（`10023940`，钩`0x505C95`）。
- `ObjectType::base_reservation_writer_eligible`：`AIBaseNormal`决定AI基地预留是否计入建筑物（`IsBaseNormal 10011810`，钩子`0x440C08`，`0x445A72`，`0x456370`）。
- `sim/radio/receive.rs`和`sim/miner/refinery_dock.rs`：`DockUnloadCell`处的码头垫（`10014540`，挂钩`0x43CA80`）以及面向单元的对接和卸载（`GetDockUnloadFacing 10044C00`，挂钩`0x7376D9`，`0x73DF66`）；然后，Mission_Unload 会精确比较正面，并让中间摆动的炮塔通过。

`SlamSound` 替换放置类型的`BuildingSlam`（`app/match_runtime/sound_dispatch.rs`、`10010290`、钩子`0x4FB2FD`）。读取`UnitSell`、`SecretLab.GenerateOnCapture`、`ReverseEngineersVictims`、`ProduceCashDisplay` 和`AIInnerBase`（`rules/ares_building_type.rs` 中的`ResidualBuildingTypeRules`），以及RulesExt `UnitsUnsellable` 和其他`[General]` 键（`AresGeneralRules`）。 `UnitSell`、`UnitsUnsellable`、`ReverseEngineersVictims` 和 `ProduceCashDisplay` 被消耗 ([ares-reverse-engineering.md](ares-reverse-engineering.md))。

### 第 2 部分中未涵盖 <a id="not-covered-in-part-2"></a>

- `SecretLab.GenerateOnCapture`：Ares秘密实验室重做的一部分（`SecretLab.PossibleBoons`、`UpdateSecretLab`），VERA 未移植（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `MassSelectable`（`10013CF0`，钩`0x459C03`）：股票波段选择测试保持不变。
- Mission_Open 的库存 `[AudioVisual] GateUp`/`GateDown` 声音在仅玩 Ares 的游戏中播放，首先是该类型的 `GateUpSound`/`GateDownSound`（`sim::gate_runtime`、`10015670`/`100156B0`、钩子 `0x44E550`/`0x44E61E`）；其他游戏则让他们无法玩。
- `ProduceCashDisplay` (`100117C0`) 乘坐 Ares 替换的 ProduceCash 支付（`100146E0`、`10013D40`：挂钩 `0x43FD2C`、`0x4482BD`，带有升级的现金计时器），移植到 `sim::credit_income`。升级在其主机（`10014490`，钩子`0x4409F4`）上时为其`ProduceCashDelay`启动自己的计时器，因此它首先支付`ProduceCashDelay - 1`帧。
- `AIInnerBase` (`10023860`, hook `0x506306`) 被消耗：它选择 `FindBaseBuildingSite` (`sim::ai_base_site`) 的内部基键。
- `IsBaseNormal`的每栋建筑`NoBaseNormal`（`Deliver.BaseNormal=no`交付）是超级武器链的。
