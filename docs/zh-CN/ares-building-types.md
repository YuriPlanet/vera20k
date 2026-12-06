---
layout: default
title: "可选的 Ares 建筑类型：瓦砾、驻军与工程师"
lang: zh-CN
---

# 可选的 Ares 建筑类型：瓦砾、驻军与工程师

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏按 Ares 规则运行时（[Ares](ares.md)），每个构建都允许 BuildingType 在死亡时变成瓦砾、在被工程师重建时变回建筑，允许为城市战调整驻军，并改变工程师对敌方建筑的作用。其他游戏保留原版的摧毁流程（`BuildingClass::DestructionEffects @ 0x004415F0`）、驻军接纳（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`）与工程师分支（`InfantryClass::What_Action_OnObject @ 0x0051E3B0`、`InfantryClass::PerCellProcess @ 0x00519630`）。

```ini
[GAPOWR]                                ; rulesmd.ini 的 BuildingType
Rubble.Destroyed=GAPOWR_R               ; 变成的瓦砾（同一地基）
Rubble.Destroyed.Anim=FIRE3             ; 在其中心播放
Rubble.Destroyed.Owner=Default          ; Default、Invoker、Killer、Victim、Civilian、
                                        ;   Special、Neutral 或 Random
Rubble.Destroyed.Strength=0             ; 0：完整；>0：封顶；-100..-1：百分比
Rubble.Destroyed.Remove=no              ; yes：什么都不留
EngineerRepairable=yes                  ; 未设置：用 Repairable=
IsPassable=no                           ; yes：Foot 可以穿过它的格子

[GAPOWR_R]
Rubble.Intact=GAPOWR                    ; 友方工程师重建出的建筑
Rubble.Intact.Strength=-1               ; 默认值：Strength 的 1%

[CABHUT01]                              ; 一座可驻守的建筑
UC.PassThrough=50%                      ; 被弹开的射击改为命中一名乘员
UC.FatalRate=10%                        ; ……该乘员当场死亡
UC.DamageMultiplier=100%                ; ……或只承受这份伤害
Bunker.Raidable=yes                     ; 空置时其他阵营可以抢占
CanBeOccupiedBy=E1,GGI                  ; 留空：任意 Occupier=

[InvisibleLow]                          ; 一个弹丸
SubjectToTrenches=no                    ; 总是穿透到乘员

[General]
EngineerDamage=0.25                     ; 0（默认）时禁止进入高于占领等级的建筑
EngineerAlwaysCaptureTech=yes
```

## VERA20K 的归属

- `rules/ares_building_type.rs`：BuildingTypeExt 的键，按 DLL 的顺序逐层读取（Ares `1000DD40`；仅 Find 的类型、动画与 InfantryType 读取器 `1000CA20`、`1000C9C0`、`1000ED90` 属于规则注册表），`CompleteInitialization`（`1000D380`）里的瓦砾地基一致性检查，以及 RulesExt 的工程师键（`LoadAfterTypeData 1002A800`）。`SubjectToTrenches=` 随弹丸读取（`rules/ares_bullet_type.rs`，BulletTypeExt `100193C0`）。
- `sim/ares_rubble.rs`：`SwitchRubble`（`1000F2B0`）、摧毁钩子（`10017160` 在 `0x441F12` 处位于 SpawnSurvivors 之前；`10017130` 与 `KickOutOfRubble 10012970` 在 `0x441F2C` 处位于 KillPassengers 之后，均来自 `combat::world_receiver`），以及工程师的重建（`100257A0`，钩子 `0x519FAF`），重建会把他以未消耗状态从新建筑里踢出。
- `sim/world/world_orders.rs`：工程师对瓦砾的行动（`10025420`，钩子 `0x51E635`）、`EngineerRepairable`（`10014850`，钩子 `0x51E4ED`，以及 `0x519FAF` 处的到达），以及针对敌对建筑动作的 `GetEngineerEnterEnemyBuildingAction`（`10025220`，钩子 `0x51E5BB`、`0x51E5E1`）与到达时的伤害（`0x519D9C`）。
- `sim/ares_garrison.rs`：乘员接纳（`10017060`，钩子 `0x457D58`，位于 `passenger::can_dock_occupier_garrison` 内）、进入时抢占其他阵营的建筑（`10017240`，钩子 `0x52297F`）以及空置后的归还（`evalRaidStatus 100136C0`，在 `0x4581CD`、`0x458729` 以及一次穿透命中之后）。被抢占的所有者随建筑一起存档并参与哈希；`production::can_sell_building` 会拒绝出售被抢占的建筑（`10017200`，钩子 `0x4494D2`）。
- `sim/world/object_entry.rs` 与 `object_turn.rs`： Infantry 与 Unit 的 `Can_Enter_Cell` 建筑分支里的 `IsPassable`（`10014D70`，钩子 `0x51C4C8`；`10015100`，钩子 `0x73F7B0`），以及闲置步兵被建筑挤开（`10014DB0`，钩子 `0x51BD4C`）。
- `sim/combat/world_receiver.rs`：`BulletClass_Detonate` 的 Ares 效果里的 `DamageOccupants`（`10019AC0`；`100536E0`，钩子 `0x46920B`），只对被弹开的射击生效，位于 AttachEffect 之后、永久心灵控制之前；穿透的射击会被中和。

## 未覆盖

- 瓦砾对的两侧地基不一致时，Ares 会致命报错中止；VERA 只记日志并断开这对链接。
- `EngineerRepairable` 的黑幕建筑格子分支（`0x51FA82`）在 VERA 中没有对应实现。RepairTrench（`0x5E`）与 EngineerDamage（`0x57`）光标见 [ares-cursors.md](ares-cursors.md)。
- 乘员身上的 TechnoExt `GarrisonedIn`（只有 Ares 的战壕会读它）。
- `SolidHeight`、`SolidLevel`、`SubjectToBuildings` 与 `AlliedSolidTransparency` 属于[火线链](ares-line-of-fire.md)。
- 出售、占领、降级与电力相关的键：见下面第 2 部分。

## 第 2 部分：出售、归还、占领、电力与 AI 键

```ini
[GAPOWR]                                ; rulesmd.ini 的 BuildingType
BuildupTime=0.1                         ; 分钟；未设置：用 [General] BuildupTime=
SellTime=0.05                           ; 分钟；未设置：跟随建造时间
Returnable=yes                          ; 未设置：用 [General] ReturnStructures=
LostEvaEvent=EVA_TechBuildingLost       ; 默认值；none：静默
Message.Capture=MSG:OilCaptured         ; CSF 标签，向玩家显示
Message.Lost=MSG:OilLost
Degrade.Amount=5                        ; 未设置：用 Degrade.AmountConsumer/Normal
Degrade.Percentage=50%                  ; 未设置：用 [General] Degrade.Percentage
AIBuildCounts=3,2,1                     ; 按 AI 难度，最难在前
AIExtraCounts=1,1,0                     ; 最多再随机追加这么多
AIBaseNormal=yes                        ; 未设置：用原版 BaseNormal 判断

[GAREFN]                                ; artmd.ini，该类型的 Image=
DockUnloadCell=3,1                      ; 停靠垫偏移（默认 3,1）
DockUnloadFacing=8                      ; 0..31（默认 8，朝东）

[Americans]                             ; 一个国家
Degrades=no                             ; 未设置：取反 MultiplayPassive=

[Americans]                             ; 地图里的阵营，按 [Houses] 的写法
Degrades=yes                            ; 未设置：用该国家的答案

[General]
ReturnStructures=no
Degrade.Enabled=no
Degrade.Percentage=                     ; 未设置：用 ConditionYellow=
Degrade.AmountNormal=0
Degrade.AmountConsumer=1
TogglePowerAllowed=no
TogglePowerDelay=45

[IQ]
TogglePower=-1                          ; 电脑平衡电力所需的 IQ
```

- `rules/ares_building_type.rs` 读取 BuildingTypeExt 的键（`1000DD40`，美术相关的经 `1000FAE0` 与 `1000FBF0`）与 RulesExt 的键（`LoadBeforeTypeData 1002AB60`、`LoadAfterTypeData 1002A800`）；`LostEvaEvent` 在 `RuleSet::bind_type_eva_references` 中与 EVAMD 绑定，国家的 `Degrades` 则随其他 CountryExt 键一起在 `native_processing.rs` 中读取（`1001C5D0`，由 `1001BDC0` 继承）。地图阵营节的 `Degrades=`（HouseExt `10021A70`，钩子 `0x50114D` 位于 `HouseClass::Read_Scenario_INI` 末尾）由场景阵营引导逻辑读取，并覆盖国家的答案（`HouseState::ares_degrades`）。
- `rules/buildup_asset_catalog.rs`：`UpdateBuildupFrames`（`1000F450`，钩子 `0x45F2B4`、`0x465A48`、`0x45EAA5`）按 Ares 的“先除后乘”顺序，从 `BuildupTime` 换算建造帧数、从 `SellTime` 换算出售帧数；任务处于 Selling 时，`sim/building_construction.rs` 以该出售速率启动任何建筑形态动画（`100144E0`，钩子 `0x447A63`）。
- `sim/world/house_defeat.rs`：Blowup_All 把最初属于被动阵营的建筑归还给它（`10024150`，钩子 `0x4FC731`），击杀其乘员、归还时不发通知、重置为 Guard，并停用 `NeedsEngineer=` 的建筑。
- `sim/world/world_orders.rs` 与应用的 `sound_dispatch`、`eva_producers`、`input::messages`：被占领科技建筑的 `LostEvaEvent`，以及面向玩家的 `Message.Lost`/`Message.Capture` 文本行（`10013E40`，钩子 `0x44840B`）。
- `sim/ares_degrade.rs`：每个 `DamageDelay` 上按低电力降级（`100247A0`，钩子 `0x4F8B08`）；计时器的各次到期由帧推导（House 构造函数在第 0 帧启动它，钩子则在每次到期时重启）。
- `sim/ares_toggle_power.rs`：电脑的电力平衡（`UpdateTogglePower 100228A0`，钩子 `0x4F8440`），经由 `GoOffline` 与 `GoOnline`。
- `sim/base_plan_generation.rs`：AI 建造列表里 `AIBuildCounts`/`AIExtraCounts` 的副本（`10023940`，钩子 `0x505C95`）。
- `ObjectType::base_reservation_writer_eligible`：`AIBaseNormal` 决定 AI 基地预留是否把该建筑计入（`IsBaseNormal 10011810`，钩子 `0x440C08`、`0x445A72`、`0x456370`）。
- `sim/radio/receive.rs` 与 `sim/miner/refinery_dock.rs`：`DockUnloadCell` 处的停靠垫（`10014540`，钩子 `0x43CA80`），以及单位停靠与卸载时的朝向（`GetDockUnloadFacing 10044C00`，钩子 `0x7376D9`、`0x73DF66`）；随后 Mission_Unload 会精确比较朝向，并允许炮塔转到一半时通过。

`SlamSound` 会替换已放置类型的 `BuildingSlam`（`app/match_runtime/sound_dispatch.rs`，`10010290`，钩子 `0x4FB2FD`）。`UnitSell`、`SecretLab.GenerateOnCapture`、`ReverseEngineersVictims`、`ProduceCashDisplay` 与 `AIInnerBase` 都会被读取（`rules/ares_building_type.rs` 中的 `ResidualBuildingTypeRules`），RulesExt 的 `UnitsUnsellable` 则随其他 `[General]` 键一起读取（`AresGeneralRules`）。`UnitSell`、`UnitsUnsellable`、`ReverseEngineersVictims` 与 `ProduceCashDisplay` 已有消费方（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。

### 第 2 部分未覆盖

- `SecretLab.GenerateOnCapture`：属于 Ares 秘密实验室改造（`SecretLab.PossibleBoons`、`UpdateSecretLab`），VERA 未移植（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `MassSelectable`（`10013CF0`，钩子 `0x459C03`）：仍用原版的框选判断。
- Mission_Open 的原版 `[AudioVisual] GateUp`/`GateDown` 音效只在按 Ares 规则运行的游戏中播放，且先播该类型的 `GateUpSound`/`GateDownSound`（`sim::gate_runtime`，`10015670`/`100156B0`，钩子 `0x44E550`/`0x44E61E`）；其他游戏不播放它们。
- `ProduceCashDisplay`（`100117C0`）依附于 Ares 替换后的 ProduceCash 支付（`100146E0`、`10013D40`：钩子 `0x43FD2C`、`0x4482BD`，含各升级的现金计时器），已在 `sim::credit_income` 中移植。升级在装到宿主上时（`10014490`，钩子 `0x4409F4`）会为自己的 `ProduceCashDelay` 启动计时器，因此它第一次付款要等到 `ProduceCashDelay - 1` 帧之后。
- `AIInnerBase`（`10023860`，钩子 `0x506306`）已有消费方：它为 `FindBaseBuildingSite` 挑选内圈基地键（`sim::ai_base_site`）。
- `IsBaseNormal` 里逐建筑的 `NoBaseNormal`（即 `Deliver.BaseNormal=no` 的交付）属于超级武器链。
