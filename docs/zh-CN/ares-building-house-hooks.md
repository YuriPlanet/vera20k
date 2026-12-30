---
layout: default
title: "可选的 Ares 建筑、阵营、步兵与 SWType 钩子"
lang: zh-CN
---

# 可选的 Ares 建筑、阵营、步兵与 SWType 钩子

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏按 Ares 规则运行时（[Ares](ares.md)），每个构建都会接上这些钩子；其他游戏保留下文点名的每一条原版路径。本页覆盖 `Ext/Building/Hooks.cpp`、`Hooks.Foundation.cpp`、`Ext/House/*.cpp`、`Ext/HouseType/Hooks.cpp`、`Ext/Infantry/*.cpp` 与 `Ext/SWType/Hooks.cpp` 里的钩子。末尾的表格给出每个钩子的处置；其他页面已描述过的钩子标为“先前已移植”。

```ini
[MyYard]                     ; BuildingType
MassSelectable=no            ; 框选会跳过它（未设置：原版 1x1 UndeploysInto 测试）

[MyAnim]                     ; artmd.ini，带 MakeInfantry= 的动画
MakeInfantryOwner=victim     ; 现在还用于 InfDeath 表、病毒、变异与 PlayAnimAt 动画

[GlobalControls]
AllowBypassBuildLimit=no,no,yes  ; 也让困难 AI 队伍忽略 BuildLimit
AllowParallelAIQueues=no         ; 电脑阵营每类工厂同一时间只造一个
```

## AI 基地计划、队伍与生产

基地计划会复制整个优先级列表（`0x505B58`、`0x505C34`）；规划防御时，若列表不足四项，会在任何抽取之前补上防御节点（`10023B30`、`0x505CF1`）。TaskForce 条目只有在所属类型的 `BuildLimit` 能为整个条目留出余量时才会被工厂接纳，除非难度的 `AllowBypassBuildLimit` 已设置；否则它走招募路径（`100240D0`、`0x50965E`）。单位、步兵与飞机的选择器用 `RandomRanged(0, 99)` 对照 `FillEarliestTeamProbability`，而不是原版的 `RandomRanged(0, 0x7FFFFFFE)` 阈值；收割机分支则按有符号比较 TechLevel（HouseExt::GetTypeToProduce `100216A0`，钩子 `0x4FEA60`、`0x4FEEE0`、`0x4FF210`）。战役之外，对 `MultiplayPassive` 阵营的怒气会被忽略（`10023FB0`、`0x504796`）。建造场的队列更新还会刷新防御条带（`10025100`、`0x509140`）。

玩家造完的建筑在等一座已通电的工厂。只有当 `FindFactory(1, 1)` 找得到时，它的建造图标才显示 Ready，否则仍画成在建（`100251D0`、`0x6A9822`）。建筑页与防御页的热键询问 `FindFactory(0, 1)`（`10025150`、`10025130`；`0x535DB6`、`0x535E76`），所以没有这样的工厂就放不下任何东西。点击建造图标询问 `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)`（`10025170`、`0x6AB312`）。只有无电或被停用的工厂可用时，点击会静默结束：既不放弃，也不播 EVA。一个都匹配不上时，才给原版的放弃与“无法执行”。

设成 `AllowParallelAIQueues=no` 后，电脑阵营每个类别（建筑、步兵、载具、舰船、飞机）同一时间只在一座工厂建筑里开工：第一个尝试的会占住该阵营的槽位，哪怕穷得开不了工，其他工厂只能等（`10024E00`、`0x4502F4`）。单位、步兵或飞机离场时（`0x444119`、`0x444131`、`0x443CCA`）、工厂放弃产品时（`0x4CA07A`）、或建筑被移除时（Ares 的 `AnnounceInvalidPointer`，`0x7258D0`），槽位释放。已放置的建筑会一直占着建筑槽位：建筑离场的钩子（`0x44531F`）永远到不了，因为离场一开始就把该阵营的建筑选择设为 -1（`0x444F3F`），钩子之前的比较（`0x44531B`）随之失败。该键默认 yes，即保持原版的并行生产。它也是 Phobos 的禁止项所读的同一个门控（[phobos-parallel-ai-queues.md](phobos-parallel-ai-queues.md)），所以两者不会在同一局里生效，并共用该阵营的槽位（`sim::ai_base_building`）。

## 建筑

没有 `Harvester=` 的 FreeUnit 以 Area_Guard 起步（`10014390`、`0x446E9F`）。军械库的受训者走医院的出口位置（`10014100`、`0x444D26`）；处于 Mission_Unload 的医院或军械库会把第一位乘客踢出去（`100145B0`、`0x44D8A1`）。被 EMP 的发电厂不发电（`10014440`、`0x44E855`）。GoOnline 与 GoOffline 会记住电源开关的状态，Temporal 释放时恢复该状态，而不是把建筑强行打开（`0x452287`、`0x452393`、`0x452210`）。未配工程师的 `NeedsEngineer=` 建筑，其动画仍算作已通电（`0x4467D6`、`0x451A54`、`0x454BF7`）。`MassSelectable` 决定框选是否收它（`10013CF0`、`0x459C03`）。`Deliver.BaseNormal=no` 的交付不提供己方基地邻接，但仍可用于 BuildOffAlly（`10014890`、`0x4A8FF5`）。

## 步兵

InfDeath 表里的动画（InfantryExplode、FlamingInfantry、电击动画、InfantryHeadPop、InfantryNuked、InfantryBrute）调用 SetMakeInfOwner 时不传调用者；InfantryVirus 与 InfantryMutate 则带上凶手的阵营，而 `invoker` 类病毒动画会丢掉自己的重映射（`10025D20`、`10025F50`、`10025EB0`）。伞降与 NotHuman 的病毒动画按同样方式归属，并在其类型没有 `SpawnsParticle` 时保留（`10025EF0`）。TAction 的 PlayAnimAt 按触发器的阵营认领 `MakeInfantry=` 动画（`10025C20`、`0x6E232E`）。持有 C4 能力的等级会像 `C4=` 类型那样安放并进入目标建筑所在格子（`0x51A4D2`、`0x51C325`）。惊慌的步兵不会在 Beach 或 Water 地形上卧倒（`100256F0`、`0x5201CC`）。

## 超级武器

Fire_SW 之后仍处于充能状态的 Super（ClickFire 被拒绝）不会惊动任何电脑阵营（`10034C70`、`0x4FAF2A`）。AI 的进攻型 SW 目标扫描会跳过隐形对象，且不为它们抽取（`10034C50`、`0x50CFAA`）。

## 已等价

自定义地基本就用完整的格子列表、精确的覆盖格子去重、自己的宽度与雷达形状，以及无限制的放置预览；国家菜单没有 0..9 上限，随机挑选使用 Ares 的权重；缺少船坞或基地单位的情况已处理；FindBuildable 就是既有的候选判断；第二个超级武器动画阶段与析构函数的 Super 更新一致；战役 GameOptions 保持超级武器开启。每处钩子都有代码引用。

## 残留

- 储量格（`0x44D755`、`0x709B4E`；ares-tiberium.md）。储量本身已移植到 `sim::ares_tiberium_storage`。
- Doggie（`0x51F628`、`0x518CB3`、`0x51ABD7`、`0x5200C1`）、`DeathAnims=` 所有者（`0x51849A`）、Mission_Guard 的 SW 门控（`0x449716`）与 ICBM 补给箱的 Ares 核弹类型（`0x6CEEB0`）：在原版数据上处于休眠。
- 表现层与输入：`Message.SilosNeeded`（`0x4F8C23`）、Money SW 的工具提示（`0x6A932B`）、观战者条带（`0x6AA0CA`、`0x6AA164`）、两栖单位的水声（`0x51D799`），以及 Phobos 之外子弹动画的 MakeInfantryOwner（`0x469C4E`）。
- GarrisonedIn（`0x51DF38`、`0x51DFFD`、`0x518434`）。

## 钩子表

“已移植”指在本链中实现；“等价”指 VERA 本就这样，代码中引用了该钩子；“不适用”指 VERA 没有对应实现。3.0 DLL 已移除的钩子不在此列。

### Building/Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `43CA80` | BuildingClass_ReceivedRadioCommand_DockUnloadCell | `10014540` | 先前已移植 |
| `43FD2C` | BuildingClass_Update_ProduceCash | `100146E0` | 已移植：`credit_income::produce_cash_step` |
| `44019D` | BuildingClass_Update_Battery | `10014690` | 先前已移植 |
| `4409F4` | BuildingClass_Put_ProduceCash | `10014490` | 移植：升级的现金计时器在 Put 时按其 `ProduceCashDelay` 启动（`credit_income::ares_produce_cash_on_put`），随后处理正在放置的升级的工厂计划，按其自身类型和 Country，而不是宿主的（`try_install_building_upgrade`） |
| `440C08` | BuildingClass_Put_AIBaseNormal | `10014460` | 先前已移植 |
| `44266B` | BuildingClass_ReceiveDamage_Destroyed | `10014520` | 移植：受损建筑在 DestructionEffects ([ares-warhead-residuals.md](ares-warhead-residuals.md)) 之后运行 `building_death_announcement` |
| `444D26` | BuildingClass_KickOutUnit_ArmoryExitBug | `10014100` | 移植：军械库的出口走 Hospital 岗位（`production_queue::ExitProducer`） |
| `445A72` | BuildingClass_Remove_AIBaseNormal | `10014580` | 先前已移植 |
| `4467D6` | BuildingClass_Place_NeedsEngineer | `100143C0` | 移植：未配工程师的 NeedsEngineer 在开头算作 Powered (`anim_power_policy`) |
| `446E9F` | BuildingClass_Place_FreeUnit_Mission | `10014390` | 移植：Area_Guard 上诞生了一个非收割机 FreeUnit (`production_refinery`) |
| `447A63` | BuildingClass_QueueImageAnim_Sell | `100144E0` | 先前已移植 |
| `4482BD` | BuildingClass_ChangeOwnership_ProduceCash | `10013D40` | 已移植：`credit_income::produce_cash_on_owner_change` |
| `44840B` | BuildingClass_ChangeOwnership_Tech | `10013E40` | 先前已移植 |
| `44BB1B` | BuildingClass_Mi_Repair_Promote | `10014170` | 不适用：军械库晋升部门的空受训者守卫，VERA 不移植 |
| `44C844` | BuildingClass_MissionRepair_Reload | `10014190` | 移植：每个泊位的重装计时器（BuildingExt DockReloadTimers）与 TechnoType 的 `ReloadRate`（`sim::docking::airfield_reload`）；Ares 从未写入的槽位读作 0 |
| `44D4CA` | BuildingClass_Mi_Missile_NoReport | `10014130` | 先前已移植 |
| `44D755` | BuildingClass_GetPipFillLevel_Tiberium | `10013FD0` | 残留：存储点数 (ares-tiberium.md) |
| `44D760` | BuildingClass_Destroyed_UnitLost | `10013F10` | 已移植：building `EVA.Lost` (`combat::ares_building_lost_event`) |
| `44D8A1` | BuildingClass_UnloadPassengers_Unload | `100145B0` | 移植：医院/军械库的 Mission_Unload 会踢出第一名乘客（`building_missions::mission_unload`） |
| `44E855` | BuildingClass_PowerProduced_EMP | `10014440` | 移植：EMP 工厂不输出电力 (`power_system`) |
| `4509B4` | BuildingClass_UpdateRepair_Funds | `10014630` | 先前已移植 |
| `451A54` | BuildingClass_PlayAnim_NeedsEngineer | `10014400` | 移植：新插槽动画相同 (`building_art`) |
| `4521C8` | BuildingClass_Disable_Temporal_Factories | `10013FA0` | 移植：`ObjectSubstrate::set_building_online_for_temporal` 排队刷新，在工厂清扫之前运行（`Simulation::ares_refresh_temporal_factories`） |
| `452210` | BuildingClass_Enable_TogglePower | `10013FB0` | 移植：Temporal 释放会恢复它，而不是强制锁定 |
| `452218` | BuildingClass_Enable_Temporal_Factories | `10013FA0` | 移植：与`4521C8`。 LetGo (0x71ABC0) 从大约 15 个无规则调用站点运行，因此刷新等待扫描；之间的队列顺序读取旧的保留 |
| `452287` | BuildingClass_GoOnline_TogglePower | `10014090` | 移植：GoOnline 记录 TogglePower_HasPower (`building_power`) |
| `452393` | BuildingClass_GoOffline_TogglePower | `10014070` | 移植：GoOffline 记录它 |
| `454BF7` | BuildingClass_UpdatePowered_NeedsEngineer | `100145F0` | 移植：与电源更新相同(`update_building_anim_power`) |
| `4555D5` | BuildingClass_IsPowerOnline_KeepOnline | `100140B0` | 先前已移植 |
| `456370` | BuildingClass_UnmarkBaseSpace_AIBaseNormal | `100145C0` | 先前已移植 |
| `459C03` | BuildingClass_CanBeSelectedNow_MassSelectable | `10013CF0` | 已移植：`MassSelectable` band selection (`ObjectType::band_selectable`) |
| `4A8FF5` | MapClass_CanBuildingTypeBePlacedHere_Ignore | `10014890` | 移植：NoBaseNormal 交付仍然服务于 BuildOffAlly (`is_within_build_area`) |
| `51E4ED` | InfantryClass_GetActionOnObject_EngineerRepairable | `10014850` | 先前已移植 |
| `51FA82` | InfantryClass_GetActionOnCell_EngineerRepairable | `10014810` | 不适用：What_Action_OnCell (0x51F953..0x51FAAB) 的雾化构建分支未移植 |
| `709B4E` | TechnoClass_DrawPipscale_SkipSkipTiberium | `100148B0` | 残留：存储点数 (ares-tiberium.md) |
| `7376D9` | UnitClass_ReceivedRadioCommand_DockUnload_Facing | `10014970` | 先前已移植 |
| `73DF66` | UnitClass_Mi_Unload_DockUnload_Facing | `10014910` | 先前已移植 |

### Building/Hooks.Foundation.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `45EC90` | BuildingTypeClass_GetFoundationWidth | `10015310` | 等价：custom width (`Foundation::dimensions`) |
| `45ECA0` | BuildingTypeClass_GetFoundationHeight | `100152D0` | 先前已移植 |
| `4A8C77` | DisplayClass_ProcessFoundation1_UnlimitBuffer | `10015340` | 等价：无固定地基缓冲区 (`selection_overlay`) |
| `4A8DD7` | DisplayClass_ProcessFoundation2_UnlimitBuffer | `100153B0` | 等价：无固定地基缓冲区 |
| `568411` | MapClass_AddContentAt_Foundation_P1 | `10015490` | 等价：full foundation list (`occupancy::hidden_diagonal_cells`) |
| `568565` | MapClass_AddContentAt_Foundation_OccupyHeight | `10015420` | 等价：精确覆盖格子去重 (`hidden_diagonal_cells`) |
| `568841` | MapClass_RemoveContentAt_Foundation_P1 | `10015520` | 等价：关于移除的完整基础列表 |
| `568997` | MapClass_RemoveContentAt_Foundation_OccupyHeight | `100154B0` | 等价：精确去重、删除时有符号保护 (`decrement_guarded`) |
| `6563B0` | RadarClass_UpdateFoundationShapes_Custom | `10015580` | 等价：相同 (`radar_foundation_brush`) |
| `656584` | RadarClass_GetFoundationShape | `10015540` | 等价：从宽度/高度自定义雷达形状 (`radar_foundation_brush`) |
| `6D50FB` | sub_6D5030_CustomFoundation | `100155C0` | 先前已移植 |
| `6D5573` | sub_6D5030_CustomFoundation | `100155C0` | 先前已移植 |

### House/Hooks.BasePlan.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `4F65BF` | HouseClass_CanAffordBase | `10023840` | 等价：不处理基地单位 (`ai_build_need`) |
| `5051E0` | HouseClass_FirstBuildableFromArray | `100238E0` | 等价：FindBuildable = `candidate_allowed` (`ai_buildable`) |
| `5054B0` | HouseClass_GenerateAIBuildList_EnsureSanity | `10023AF0` | 不适用：仅基地计划健全性日志 |
| `5055D8` | HouseClass_GenerateAIBuildList_SWAllowed | `10023B90` | 等价：战役游戏选项保持超级武器开启 (`base_plan_generation`) |
| `505B58` | HouseClass_GenerateAIBuildList_SkipManualCopy | `10023BD0` | 移植：整个列表副本（`recalc_base_plan`） |
| `505C34` | HouseClass_GenerateAIBuildList_FullAutoCopy | `10023B10` | 移植：从索引 0 开始的整个列表副本 |
| `505C95` | HouseClass_GenerateAIBuildList_CountExtra | `10023940` | 先前已移植 |
| `505CF1` | HouseClass_GenerateAIBuildList_PadWithN1 | `10023B30` | 移植：用防御节点填充的简短计划，无抽签 |
| `50610E` | HouseClass_FindPositionForBuilding_FixShipyard | `100238A0` | 等价：没有造船厂回答空单元格 (`naval_base_placement`) |
| `506306` | HouseClass_FindPlaceToBuild_Evaluate | `10023860` | 已移植：`AIInnerBase` picks the inner-base key (`ai_base_site::SiteKey::InnerBase`) |
| `5D705E` | MPGameMode_SpawnBaseUnit_BaseUnit | `10023C80` | 等价：没有基地单位跳过构建 (`scenario_bootstrap`) |
| `688B37` | MPGameModeClass_CreateStartingUnits_B | `10023BF0` | 不适用：Generate_Random_Units 仅在没有游戏模式对象的情况下运行 (0x686937)； VERA通过模式开始遭遇战阵营 |

### House/Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `441B30` | BuildingClass_Destroy_Refinery | `10023DA0` | 已移植：`sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4F62FF` | HouseClass_CTOR_FixNameOverflow | `10023FF0` | 等价：没有固定的 UIName 缓冲区 (`HouseUiName`) |
| `4F645F` | HouseClass_CTOR_FixSideIndices | `10024030` | 等价：任何索引下，阵营都取其 Country 的 side（`resolve_house_side_index`）；地图里的阵营在 ReadINI（`0x500B40`）中再取一次；遭遇战的 Neutral 与 Special 保留构造函数的 -1（`crew_side`），所以它们的车辆乘员是技师，建筑则没有乘员 |
| `4F7870` | HouseClass_CanBuild | `10024090` | 先前已移植 |
| `4F8440` | HouseClass_Update_TogglePower | `10024B40` | 先前已移植 |
| `4F8B08` | HouseClass_Update_DamageDelay | `100247A0` | 先前已移植 |
| `4F8C23` | HouseClass_Update_SilosNeededEVA | `10024AE0` | 移植：EVA 行（`sim::house_eva`）；残留：`Message.SilosNeeded` 文本（表现层） |
| `4F8EBD` | HouseClass_Update_HasBeenDefeated | `10024990` | 先前已移植 |
| `4F9610` | HouseClass_GiveTiberium_Storage | `10024290` | 已移植：`sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4FC731` | HouseClass_DestroyAll_ReturnStructures | `10024150` | 先前已移植 |
| `4FF563` | HouseClass_RegisterTechnoLoss_StatCounters_KeepAlive | `100245D0` | 先前已移植 |
| `4FF71B` | HouseClass_RegisterTechnoGain_StatCounters_KeepAlive | `10024580` | 先前已移植 |
| `500CC5` | HouseClass_InitFromINI_FixBufferLimits | `10024480` | 先前已移植 |
| `504796` | HouseClass_AddAnger_MultiplayPassive | `10023FB0` | 移植：对战役之外的 MultiplayPassive 阵营没有愤怒 (`update_anger_nodes`) |
| `505360` | HouseClass_PrerequisitesForTechnoTypeAreListed | `10024520` | 先前已移植 |
| `508C7F` | HouseClass_UpdatePower_Auxiliary | `10024650` | 先前已移植 |
| `508D32` | HouseClass_UpdatePower_LocalDrain1 | `10024690` | 先前已移植 |
| `508D4A` | HouseClass_UpdatePower_LocalDrain2 | `10024760` | 先前已移植 |
| `508E66` | HouseClass_UpdateRadar_Battery | `10024780` | 先前已移植 |
| `508EBC` | HouseClass_Radar_Update_CheckEligible | `10024550` | 先前已移植 |
| `508F91` | HouseClass_SpySat_Update_CheckEligible | `10024620` | 先前已移植 |
| `50965E` | HouseClass_CanInstantiateTeam | `100240D0` | 工厂仅在BuildLimit 内允许TaskForce 条目 |
| `522D75` | InfantryClass_Slave_UnloadAt_Storage | `10024B60` | 已移植：`sim::ares_tiberium_storage` (ares-tiberium.md) |
| `73E4A2` | UnitClass_Mi_Unload_Storage | `10024BC0` | 已移植：`sim::ares_tiberium_storage` (ares-tiberium.md) |

### House/Hooks.100.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `4FEA60` | HouseClass_AI_UnitProduction | `10023410` | 移植：带有有符号 TechLevel 的 Harvester 分支，然后是 GetTypeToProduce 的 `RandomRanged(0, 99)` (`ai_unit_choice`) |
| `4FEEE0` | HouseClass_AI_InfantryProduction | `100233B0` | 已移植：GetTypeToProduce draw (`ai_unit_choice::pick`) |
| `4FF210` | HouseClass_AI_AircraftProduction | `10023350` | 移植：GetTypeToProduce 绘制 |

### House/Hooks.Queue.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `443CCA` | BuildingClass_KickOutUnit_AircraftType | `10024D60` | 已移植：frees the aircraft slot (`production_queue::exit_produced_object`) |
| `444119` | BuildingClass_KickOutUnit_UnitType | `10024DC0` | 移植：通过单位自己的`Naval=`（相同）释放车辆或船只槽位 |
| `444131` | BuildingClass_KickOutUnit_InfantryType | `10024DA0` | 移植：释放步兵槽位（相同） |
| `44531F` | BuildingClass_KickOutUnit_BuildingType | `10024D80` | 不适用：无法访问，退出将 0x44531B 比较读取设置为 -1（位于 0x444F3F） |
| `4502F4` | BuildingClass_Update_Factory | `10024E00` | 已移植：serial AI queues under `AllowParallelAIQueues=no` (`factory_ai::parallel_start_allowed`, `RuleSet::serial_ai_queues_act`) |
| `4CA07A` | FactoryClass_AbandonProduction | `10024EE0` | 移植：任何工厂被放弃的产品都会释放其槽位（`factory_lifecycle::settle_abandoned`） |
| `509140` | HouseClass_Update_Factories_Queues | `10025100` | 移植：建筑类型更新还刷新了战斗（防御）队列（`update_factory_queue`）；侧边栏重绘标志属于表现层 |
| `50B370` | HouseClass_ShouldDisableCameo | `10024F80` | 移植：替换每个调用者的 CheckBuildLimit（BuildLimitRemaining 减去队列，持有的对象计数一次，AirportBound 限制继续到 BuildLimit，一个可用的工厂） |
| `535DB6` | SetStructureTabCommandClass_Execute_Power | `10025150` | 移植：建筑页热键会询问已通电的工厂（`dispatch::ready_tab_factory`） |
| `535E76` | SetDefenseTabCommandClass_Execute_Power | `10025130` | 移植：防御页热键会询问已通电的工厂（`dispatch::ready_tab_factory`） |
| `6A9822` | StripClass_Draw_Power | `100251D0` | 移植：完成的建筑只有在 `FindFactory(1, 1)` 找到已通电工厂时才显示 Ready（`SidebarProjectionState::factory_statuses`） |
| `6AB312` | SidebarClass_ProcessCameoClick_Power | `10025170` | 移植：点击图标会询问 `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)`，只有未通电工厂时静默结束（`dispatch::ready_cameo_factory`、`production::ares_object_factory`） |

### House/Hooks.Academy.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `413FD2` | AircraftClass_Init_Academy | `10023600` | 先前已移植 |
| `442D1B` | BuildingClass_Init_Academy | `100236D0` | 先前已移植 |
| `445905` | BuildingClass_Remove_Academy | `10023690` | 先前已移植 |
| `446366` | BuildingClass_Place_Academy | `10023750` | 先前已移植 |
| `448AB2` | BuildingClass_ChangeOwnership_Remove_Academy | `10023690` | 先前已移植 |
| `4491D5` | BuildingClass_ChangeOwnership_Add_Academy | `10023650` | 先前已移植 |
| `517D51` | InfantryClass_Init_Academy | `10023790` | 先前已移植 |
| `735678` | UnitClass_Init_Academy | `100237C0` | 先前已移植 |
| `74689B` | UnitClass_Init_Academy | `100237C0` | 先前已移植 |

### House/Hooks.Firewall.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `6FF008` | TechnoClass_Fire_FSW | `10024C00` | 先前已移植（火风暴链） |
| `6FF860` | TechnoClass_Fire_FSW | `10024C00` | 先前已移植（火风暴链） |

### House/Body.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `4F6532` | HouseClass_CTOR | `100230E0` | 不适用：HouseExt 分配；Ares 的阵营状态住在`HouseState` |
| `4F7371` | HouseClass_DTOR | `10023100` | 不适用：HouseExt 释放 |
| `50114D` | HouseClass_InitFromINI | `10023140` | 移植：地图阵营段的 `Degrades=`（`HouseState::read_ares_degrades`），在降级更新中覆盖国家的设置 |
| `503040` | HouseClass_SaveLoad_Prefix | `10023230` | 不适用：ExtMap流前缀； VERA 序列化`HouseState` |
| `504069` | HouseClass_Load_Suffix | `10023160` | 不适用：ExtMap加载后缀 |
| `504080` | HouseClass_SaveLoad_Prefix | `10023230` | 不适用：ExtMap 流前缀 |
| `5046DE` | HouseClass_Save_Suffix | `10023270` | 不适用：ExtMap保存后缀 |

### HouseType/Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `48DA3B` | sub_48D1E0_PlayTaunt | `1001E400` | 先前已移植（File.Taunt） |
| `4E3562` | Game_GetFlagSurface | `1001DCE0` | 先前已移植 |
| `4E3792` | HTExt_Unlimit1 | `1001DD70` | 等价：国家菜单没有 0..9 上限 (`country_choices`) |
| `4E38D8` | LoadPlayerCountryString | `1001DF10` | 等价：`MenuText.Status`（国家介绍） |
| `4E3A6A` | hWnd_PopulateWithCountryNames | `1001E2C0` | 先前已移植 |
| `4E3A9C` | HTExt_Unlimit2 | `1001DD80` | 等价：无上限 |
| `4E3F31` | HTExt_Unlimit3 | `1001DD90` | 等价：无上限 |
| `4E412C` | HTExt_Unlimit4 | `1001DDA0` | 等价：无上限 |
| `4E41A7` | HTExt_Unlimit5 | `1001DDB0` | 等价：无上限 |
| `4FE782` | HouseClass_AI_BaseConstructionUpdate_PickPowerplant | `1001DDC0` | 先前已移植 |
| `536438` | TauntCommandClass_Execute | `1001E290` | 先前已移植（国家演示：File.Taunt） |
| `553412` | LoadProgressMgr_Draw_LSFile | `1001DFD0` | 先前已移植 |
| `5536DA` | LoadProgressMgr_Draw_LSName | `1001E010` | 先前已移植 |
| `553A05` | LoadProgressMgr_Draw_LSSpecialName | `1001E070` | 先前已移植 |
| `553D06` | LoadProgressMgr_Draw_LSBrief | `1001DF70` | 先前已移植 |
| `69B670` | HTExt_PickRandom_AI | `1001DD30` | 等价：加权AI随机国家 |
| `69B774` | HTExt_PickRandom_Human | `1001DD50` | 等价：加权人类随机国家 (`skirmish_session`) |
| `6AA0CA` | StripClass_Draw_DrawObserverBackground | `1001E160` | 残留：观战者条带美术（ares-country-presentation.md：仅限原版图片） |
| `6AA164` | StripClass_Draw_DrawObserverFlag | `1001E1E0` | 残留：观战者条带的旗帜（相同） |
| `72B690` | LoadScreenPal_Load | `1001E0E0` | 先前已移植 |
| `752B70` | PlayTaunt | `1001E130` | 先前已移植（File.Taunt） |

### Infantry/Hooks.MakeInf.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `469C4E` | BulletClass_DetonateAt_DamageAnimSelected | `10025C90` | 残留：Phobos之外的子弹伤害动画 MakeInfantryOwner（休眠：没有原版 AnimList 动画具有 MakeInfantry）；其 -15 ZAdjust 等于 Explosion_Z_Adjust |
| `5183DE` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | 移植：paradrop InfantryVirus 所有者，不保留 SpawnsParticle (`emit_inline_virus_particle`) |
| `51849A` | InfantryClass_ReceiveDamage_DeathAnim | `10025D60` | 残留：`DeathAnims=` 所有者：原版 DeathAnims 档位未移植（原版时处于休眠状态） |
| `518575` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | 移植：NotHuman 的 InfantryVirus 所有者，相同 |
| `5185C8` | InfantryClass_ReceiveDamage_InfDeath | `10025DE0` | 先前已移植 |
| `518698` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 已移植：InfantryExplode owner (`InfantryDeathPostlude::commit`) |
| `5186F2` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植： FlamingInfantry 所有者 |
| `518755` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：电击动画所有者 |
| `5187BB` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：InfantryHeadPop 所有者 |
| `518821` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：InfantryNuked 所有者 |
| `51887B` | InfantryClass_ReceiveDamage_InfantryVirus2 | `10025F50` | 移植：步兵病毒所有者；invoker 类型会清空 Convert |
| `518A96` | InfantryClass_ReceiveDamage_InfantryMutate | `10025EB0` | 移植：MakeInfantryOwner 的 InfantryMutate 所有者 |
| `518B93` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：InfantryBrute所有者 |
| `6E232E` | ActionClass_PlayAnimAt | `10025C20` | 移植：TAction PlayAnimAt MakeInfantry 所有者 (`trigger_play_anim_at_waypoint`) |

### Infantry/Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `518434` | InfantryClass_ReceiveDamage_SkipDeathAnim | `10025640` | 残留：驻守步兵跳过其死亡动画（驻防不保留） |
| `519D9C` | InfantryClass_UpdatePosition_MultiEngineer | `10025880` | 先前已移植 |
| `519FAF` | InfantryClass_UpdatePosition_EngineerRepairsFriendly | `100257A0` | 先前已移植 |
| `51A4D2` | InfantryClass_UpdatePosition_C4Ability | `10025730` | 移植：C4 能力等级安放(`c4_plant`) |
| `51C325` | InfantryClass_IsCellOccupied_C4Ability | `10025580` | 移植：C4 能力等级进入 Sabotage 的建筑格子 (`object_entry`) |
| `51D799` | InfantryClass_PlayAnim_WaterSound | `100255F0` | 残留：水声仅适用于 AmphibiousDestroyer 外部运输（音频） |
| `51DF38` | InfantryClass_Remove | `10025660` | 残留：驻军在 Limbo 上发布（仅Ares驻军向后指针；VERA 驻军拥有自己的占领者列表） |
| `51DFFD` | InfantryClass_Put | `10025620` | 残留：GarrisonedIn 在 Unlimbo 上发布（相同） |
| `51E5BB` | InfantryClass_GetActionOnObject_MultiEngineerA | `10025540` | 先前已移植 |
| `51E5E1` | InfantryClass_GetActionOnObject_MultiEngineerB | `10025550` | 先前已移植 |
| `51E635` | InfantryClass_GetActionOnObject_EngineerOverFriendlyBuilding | `10025420` | 先前已移植 |
| `51EB48` | InfantryClass_GetActionOnObject_IvanGrinder | `100254B0` | 移植：疯狂伊凡位于盟友粉碎机上方时，除非按下强制开火键，否则回答 Grind（任务 Eaten）（`context_order::ares_ivan_grinds`） |
| `5201CC` | InfantryClass_UpdatePanic_ProneWater | `100256F0` | 移植：在海滩/水上不会出现恐慌 (`infantry_fear_turn`) |

### Infantry/Hooks.Doggie.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `518CB3` | InfantryClass_ReceiveDamage_Doggie | `10025AD0` | 残留：Doggie受伤时恐慌（休眠） |
| `51ABD7` | InfantryClass_SetDestination_Doggie | `10025B00` | 残留：Doggie站起来动（休眠） |
| `51F628` | InfantryClass_Guard_Doggie | `10025960` | 残留：Doggie坐在泰伯利亚矿上（休眠：无原版`Doggie=yes`） |
| `5200C1` | InfantryClass_UpdatePanic_Doggie | `10025B50` | 残留：Doggie对泰伯利亚矿的恐慌（休眠） |

### Infantry/Hooks.Saboteur.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `519FF8` | InfantryClass_UpdatePosition_Saboteur | `100260D0` | 先前已移植 |
| `51B2CB` | InfantryClass_SetTarget_Saboteur | `10026080` | 先前已移植 |
| `51EE6B` | InfantryClass_GetActionOnObject_Saboteur | `10025FC0` | 先前已移植 |
| `7004AD` | TechnoClass_GetActionOnObject_Saboteur | `100261F0` | 先前已移植 |

### SWType/Hooks.cpp

| 钩子 | 名称 | Ares.dll |状态 |
|---|---|---|---|
| `43BE50` | BuildingClass_DTOR_HasAnySW | `10034980` | 等价：析构函数的 Update_Owned_Supers 已经使用 `provided_supers`（`world::lifecycle`） |
| `4463F0` | BuildingClass_Place_SuperWeaponAnimsA | `10034A60` | 先前已移植 |
| `44656D` | BuildingClass_Place_SuperWeaponAnimsB | `10034AE0` | 等价：跳过原版第二个循环 (`open_super_weapon_anims`) |
| `4468F4` | BuildingClass_Place_AnnounceSW | `100349D0` | 先前已移植 |
| `449716` | BuildingClass_Mi_Guard_HasFirstSW | `100349B0` | 残留：Mission_Guard 的 SuperWeapon 门未移植（休眠：原版中没有武装 SW 建筑） |
| `450F9E` | BuildingClass_ProcessAnims_SuperWeaponsA | `10034AF0` | 先前已移植 |
| `451132` | BuildingClass_ProcessAnims_SuperWeaponsB | `10034B60` | 等价：跳过原版第二遍 |
| `457630` | BuildingClass_SWAvailable | `10034BB0` | 先前已移植 |
| `457690` | BuildingClass_SW2Available | `10034B70` | 先前已移植 |
| `4AC20C` | DisplayClass_LeftMouseButtonUp | `10034BF0` | 移植：开启 Ares 超级武器时，Ares 动作会指出已武装的类型，原版动作仅当它是已武装类型的 `Action=` 时才指出，其他情况不指出（`commands::special_place_type`） |
| `4F9004` | HouseClass_Update_TrySWFire | `10034CD0` | 先前已移植 |
| `4FAE72` | HouseClass_SWFire_PreDependent | `10034C90` | 先前已移植 |
| `4FAF2A` | HouseClass_SWDefendAgainst_Aborted | `10034C70` | 移植：仍在充能的超级武器不会警告任何阵营（`superweapon::fire`） |
| `50CFAA` | HouseClass_PickOffensiveSWTarget | `10034C50` | 移植：被隐形的集结目标会在不绘制的情况下跳过（`ai_fire::pick_best_rally_target`） |
| `653B3A` | RadarClass_GetMouseAction_CustomSWAction | `10034D00` | 先前已移植 |
| `6A932B` | StripClass_GetTip_MoneySW | `10034F80` | 残留：Money SW 工具提示文本（表现层） |
| `6A99B7` | StripClass_Draw_SuperDarken | `10034EF0` | 先前已移植 |
| `6AAEDF` | SidebarClass_ProcessCameoClick_SuperWeapons | `10034DA0` | 先前已移植 |
| `6AAF9D` | SidebarClass_ProcessCameoClick_SelectTarget | `10034D60` | 先前已移植 |
| `6CB4D0` | SuperClass_SetOnHold | `10035750` | 先前已移植 |
| `6CB70C` | SuperClass_Grant_InitialReady | `100354E0` | 先前已移植 |
| `6CB7B0` | SuperClass_Lose | `10035610` | 先前已移植 |
| `6CB920` | SuperClass_ClickFire | `10035130` | 先前已移植 |
| `6CBCDE` | SuperClass_Update_Animation | `10035870` | 先前已移植 |
| `6CBD6B` | SuperClass_Update_DrainMoney | `100358A0` | 先前已移植 |
| `6CBD86` | SuperClass_Progress_Charged | `10035730` | 先前已移植 |
| `6CBDD7` | SuperClass_AnnounceReady | `100350D0` | 先前已移植 |
| `6CBF5B` | SuperClass_GetCameoChargeStage_ChargeDrainRatio | `10035420` | 先前已移植 |
| `6CC053` | SuperClass_GetCameoChargeStage_FixFullyCharged | `100354C0` | 先前已移植 |
| `6CC0EA` | SuperClass_AnnounceQuantity | `10035070` | 先前已移植 |
| `6CC2B0` | SuperClass_NameReadiness | `100356A0` | 先前已移植 |
| `6CC390` | SuperClass_Launch | `100355C0` | 先前已移植 |
| `6CEE96` | SuperWeaponTypeClass_FindIndex | `10035A20` | 等价：自定义 SW `Type=` 名称在 SuperWeaponType 读取器中解析 |
| `6CEEB0` | SuperWeaponTypeClass_FindFirstOfAction | `100359A0` | 残留：ICBM 补给箱还带有Ares核型 SW（休眠：原版 NukeSpecial 具有 Action=Nuke） |
| `6CEF84` | SuperWeaponTypeClass_GetAction | `10035A40` | 先前已移植 |
| `6D49D1` | TacticalClass_Draw_TimerVisibility | `10035A80` | 移植：通过 IsTimerVisible `10032E80` 提供的 `SW.TimerVisibility`（`AresSuperWeaponPresentation`）（`sim::superweapon::ares_timer_visible`），在计时器线之前询问（`app/presentation/super_timers.rs`） |
