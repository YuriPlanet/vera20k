---
layout: default
title: "可选的Ares建筑、房屋、步兵和 SWType 挂钩"
lang: zh-CN
---

# 可选的Ares建筑、房屋、步兵和 SWType 挂钩 <a id="optional-ares-building-house-infantry-and-swtype-hooks"></a>

[English](../ares-building-house-hooks.md) · **简体中文** · [Deutsch](../de/ares-building-house-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares 时，每个构建都会采用这些钩子 ([Ares](ares.md))；其他游戏保留下面指定的每个库存路径。本页涵盖`Ext/Building/Hooks.cpp`、`Hooks.Foundation.cpp`、`Ext/House/*.cpp`、`Ext/HouseType/Hooks.cpp`、`Ext/Infantry/*.cpp` 和`Ext/SWType/Hooks.cpp` 的钩子。最后的表格给出了每个人的性格；挂钩其他页面已经将显示描述为“较早移植”。

```ini
[MyYard]                     ; BuildingType
MassSelectable=no            ; band boxes skip it (unset: the stock 1x1 UndeploysInto test)

[MyAnim]                     ; artmd.ini, an anim with MakeInfantry=
MakeInfantryOwner=victim     ; now also for the InfDeath table, virus, mutate and PlayAnimAt anims

[GlobalControls]
AllowBypassBuildLimit=no,no,yes  ; also lets a hard AI team ignore BuildLimit
AllowParallelAIQueues=no         ; a computer house builds in one factory per category at a time
```

## AI基地计划、团队和制作 <a id="ai-base-plans-teams-and-production"></a>

基本计划复制整个优先级列表（0x505B58、0x505C34），并且在计划防御时，在任何绘制之前用防御节点填充少于四个的列表（10023B30、0x505CF1）。除非设置了难度`AllowBypassBuildLimit`，否则特遣队条目仅在其类型`BuildLimit`为整个条目留出空间时才允许进入工厂；否则它将采用招募路径（100240D0，0x50965E）。单位、步兵和飞机选择者根据`FillEarliestTeamProbability`绘制`RandomRanged(0, 99)`，而不是库存`RandomRanged(0, 0x7FFFFFFE)`阈值，收割机分支比较签名的TechLevels（HouseExt::GetTypeToProduce 100216A0，钩子0x4FEA60、0x4FEEE0、0x4FF210）。对`MultiplayPassive`房子的愤怒在战役之外被忽略（10023FB0，0x504796）。施工场的队列更新也会刷新防御带（10025100，0x509140）。

玩家完成的建筑等待着动力工厂。仅当 `FindFactory(1, 1)` 找到一个时，它的浮雕才显示“就绪”，否则绘制为仍在构建（100251D0，0x6A9822）。结构和防御选项卡热键询问 `FindFactory(0, 1)` (10025150, 10025130; 0x535DB6, 0x535E76)，因此它们不会放置任何东西。客串点击询问 `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)` (10025170, 0x6AB312)。当只有没有电源或停用的工厂适合时，点击结束时没有放弃，也没有 EVA。当根本不适合时，它就会放弃股票并“无法遵守”。

使用`AllowParallelAIQueues=no`，计算机室一次开始在每个类别（建筑物、步兵、车辆、船舶、飞机）的一座工厂建筑中进行生产：第一个尝试的人会占用该房屋的插槽，即使太穷而无法启动，而其他任何人都会等待（10024E00，0x4502F4）。当一个单位、步兵或飞机退出时（0x444119、0x444131、0x443CCA）、当工厂放弃其产品（0x4CA07A）或当建筑物被拆除（Ares'`AnnounceInvalidPointer`、0x7258D0）时，该插槽会释放。放置的结构保留了建筑物槽位：建筑物出口的钩子（0x44531F）永远不会到达，因为出口在开始时将房屋的建筑物选择设置为-1（0x444F3F），然后在钩子（0x44531B）之前进行比较失败。该键默认为 yes，这将保持库存并行生产。这是Phobos禁止阅读的同一个门（[phobos-parallel-ai-queues.md](phobos-parallel-ai-queues.md)），因此两人从不在一场游戏中行动并共享房子的插槽（`sim::ai_base_building`）。

## 建筑物 <a id="buildings"></a>

不带 `Harvester=` 的 FreeUnit 在 Area_Guard (10014390, 0x446E9F) 上启动。军械库的受训人员占领了医院的出口哨所（10014100，0x444D26），Mission_Unload 上的医院或军械库将其第一位乘客踢出（100145B0，0x44D8A1）。 EMP 发电厂不提供电力（10014440、0x44E855）。 GoOnline 和 GoOffline 会记住切换，临时版本会恢复该切换，而不是打开构建（0x452287、0x452393、0x452210）。未经工程设计的 `NeedsEngineer=` 建筑因其动画而被视为已供电（0x4467D6、0x451A54、0x454BF7）。 `MassSelectable` 决定频段选择（10013CF0，0x459C03）。 `Deliver.BaseNormal=no` 交付不提供自己的基础邻接，但仍为 BuildOffAlly 提供服务（10014890，0x4A8FF5）。

## 步兵 <a id="infantry"></a>

InfDeath 表的动画（InfantryExplode、FlamingInfantry、the electrocution anim、InfantryHeadPop、InfantryNuked、InfantryBrute）采用 SetMakeInfOwner，无需调用程序； InfantryVirus 和 InfantryMutate 将其与杀手的房子一起带走，`invoker` 病毒动画失去了其重新映射（10025D20、10025F50、10025EB0）。 paradrop 和 NotHuman 病毒动画以相同的方式拥有并在其类型没有 `SpawnsParticle` (10025EF0) 时保留。 TAction PlayAnimAt 在触发器的房子（10025C20，0x6E232E）拥有一个 `MakeInfantry=` 动画。持有 C4 能力的等级会像 `C4=` 类型（0x51A4D2、0x51C325）一样植物并进入目标建筑物的单元格。惊慌失措的步兵不会在海滩或水上俯卧（100256F0，0x5201CC）。

## 超级武器 <a id="superweapons"></a>

Fire_SW（ClickFire 拒绝）后仍处于充电状态的 Super 没有警告计算机房（10034C70，0x4FAF2A）。 AI 的攻击性 SW 目标扫描会跳过隐形物体，而不会绘制它们（10034C50，0x50CFAA）。

## 已经同等 <a id="already-equivalent"></a>

定制基础已经使用他们的整个单元列表、精确的覆盖单元重复数据删除、他们自己的宽度和雷达形状以及无限制的放置预览；国家/地区菜单没有 0..9 上限，随机选择使用Ares权重；处理缺失的造船厂或基地单位； FindBuildable 是现有的候选测试；第二个超级武器动画通道和析构函数的超级更新匹配；战役游戏选项保持超级武器开启。代码引用了每个钩子。

## 残差 <a id="residuals"></a>

- 存储点（0x44D755、0x709B4E；ares-tiberium.md）。存储本身移植到`sim::ares_tiberium_storage`。
- Doggie（0x51F628、0x518CB3、0x51ABD7、0x5200C1）、`DeathAnims=` 所有者（0x51849A）、Mission_Guard 的 SW 门（0x449716）和 ICBM 箱的 Ares Nuke 类型（0x6CEEB0）：在零售数据上处于休眠状态。
- 演示和输入：`Message.SilosNeeded` (0x4F8C23)、Money SW 工具提示 (0x6A932B)、观察条 (0x6AA0CA、0x6AA164)、两栖水声 (0x51D799) 和Phobos外子弹动画的 MakeInfantryOwner (0x469C4E)。
- 驻守（0x51DF38、0x51DFFD、0x518434）。

## 挂钩桌 <a id="hook-table"></a>

移植：在此链中移植。等效：VERA 已经这样做了；代码引用了钩子。不适用：不存在 VERA 对应项。 3.0 DLL 删除的挂钩未列出。

### 构建/Hooks.cpp <a id="buildinghookscpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `43CA80` | BuildingClass_ReceivedRadioCommand_DockUnloadCell | `10014540` | 较早移植 |
| `43FD2C` | BuildingClass_Update_ProduceCash | `100146E0` | ported: `credit_income::produce_cash_step` |
| `44019D` | BuildingClass_Update_Battery | `10014690` | 较早移植 |
| `4409F4` | BuildingClass_Put_ProduceCash | `10014490` | ported: the upgrade's cash timer starts at Put for its `ProduceCashDelay` (`credit_income::ares_produce_cash_on_put`), then the factory plans of the upgrade being put, by its own type and Country, not the host's (`try_install_building_upgrade`) |
| `440C08` | BuildingClass_Put_AIBaseNormal | `10014460` | 较早移植 |
| `44266B` | BuildingClass_ReceiveDamage_Destroyed | `10014520` | 移植：受损建筑在 DestructionEffects ([ares-warhead-residuals.md](ares-warhead-residuals.md)) 之后运行 `building_death_announcement` |
| `444D26` | BuildingClass_KickOutUnit_ArmoryExitBug | `10014100` | ported: an Armory's exit takes the Hospital post (`production_queue::ExitProducer`) |
| `445A72` | BuildingClass_Remove_AIBaseNormal | `10014580` | 较早移植 |
| `4467D6` | BuildingClass_Place_NeedsEngineer | `100143C0` | 移植：未设计的 NeedsEngineer 在开头算作 Powered (`anim_power_policy`) |
| `446E9F` | BuildingClass_Place_FreeUnit_Mission | `10014390` | 移植：Area_Guard 上诞生了一个非收割机 FreeUnit (`production_refinery`) |
| `447A63` | BuildingClass_QueueImageAnim_Sell | `100144E0` | 较早移植 |
| `4482BD` | BuildingClass_ChangeOwnership_ProduceCash | `10013D40` | ported: `credit_income::produce_cash_on_owner_change` |
| `44840B` | BuildingClass_ChangeOwnership_Tech | `10013E40` | 较早移植 |
| `44BB1B` | BuildingClass_Mi_Repair_Promote | `10014170` | 不适用：军械库晋升部门的空实习警卫，VERA 不移植 |
| `44C844` | BuildingClass_MissionRepair_Reload | `10014190` | ported: per-docker reload timers (BuildingExt DockReloadTimers) and TechnoType `ReloadRate` (`sim::docking::airfield_reload`); a slot Ares never wrote reads 0 |
| `44D4CA` | BuildingClass_Mi_Missile_NoReport | `10014130` | 较早移植 |
| `44D755` | BuildingClass_GetPipFillLevel_Tiberium | `10013FD0` | 剩余：存储点数 (ares-tiberium.md) |
| `44D760` | BuildingClass_Destroyed_UnitLost | `10013F10` | ported: building `EVA.Lost` (`combat::ares_building_lost_event`) |
| `44D8A1` | BuildingClass_UnloadPassengers_Unload | `100145B0` | ported: Hospital/Armory Mission_Unload kicks out the first passenger (`building_missions::mission_unload`) |
| `44E855` | BuildingClass_PowerProduced_EMP | `10014440` | 移植：EMP 工厂不输出电力 (`power_system`) |
| `4509B4` | BuildingClass_UpdateRepair_Funds | `10014630` | 较早移植 |
| `451A54` | BuildingClass_PlayAnim_NeedsEngineer | `10014400` | 移植：新插槽动画相同 (`building_art`) |
| `4521C8` | BuildingClass_Disable_Temporal_Factories | `10013FA0` | ported: `ObjectSubstrate::set_building_online_for_temporal` queues the refresh, run before the factory sweep (`Simulation::ares_refresh_temporal_factories`) |
| `452210` | BuildingClass_Enable_TogglePower | `10013FB0` | 移植：临时释放会恢复它，而不是强制锁定 |
| `452218` | BuildingClass_Enable_Temporal_Factories | `10013FA0` | 移植：与`4521C8`。 LetGo (0x71ABC0) 从大约 15 个无规则调用站点运行，因此刷新等待扫描；之间的队列顺序读取旧的保留 |
| `452287` | BuildingClass_GoOnline_TogglePower | `10014090` | 移植：GoOnline 记录 TogglePower_HasPower (`building_power`) |
| `452393` | BuildingClass_GoOffline_TogglePower | `10014070` | 移植：GoOffline 记录它 |
| `454BF7` | BuildingClass_UpdatePowered_NeedsEngineer | `100145F0` | 移植：与电源更新相同(`update_building_anim_power`) |
| `4555D5` | BuildingClass_IsPowerOnline_KeepOnline | `100140B0` | 较早移植 |
| `456370` | BuildingClass_UnmarkBaseSpace_AIBaseNormal | `100145C0` | 较早移植 |
| `459C03` | BuildingClass_CanBeSelectedNow_MassSelectable | `10013CF0` | ported: `MassSelectable` band selection (`ObjectType::band_selectable`) |
| `4A8FF5` | MapClass_CanBuildingTypeBePlacedHere_Ignore | `10014890` | 移植：NoBaseNormal 交付仍然服务于 BuildOffAlly (`is_within_build_area`) |
| `51E4ED` | InfantryClass_GetActionOnObject_EngineerRepairable | `10014850` | 较早移植 |
| `51FA82` | InfantryClass_GetActionOnCell_EngineerRepairable | `10014810` | 不适用：What_Action_OnCell (0x51F953..0x51FAAB) 的雾化构建臂未移植 |
| `709B4E` | TechnoClass_DrawPipscale_SkipSkipTiberium | `100148B0` | 剩余：存储点数 (ares-tiberium.md) |
| `7376D9` | UnitClass_ReceivedRadioCommand_DockUnload_Facing | `10014970` | 较早移植 |
| `73DF66` | UnitClass_Mi_Unload_DockUnload_Facing | `10014910` | 较早移植 |

### 建筑/Hooks.Foundation.cpp <a id="buildinghooksfoundationcpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `45EC90` | BuildingTypeClass_GetFoundationWidth | `10015310` | equivalent: custom width (`Foundation::dimensions`) |
| `45ECA0` | BuildingTypeClass_GetFoundationHeight | `100152D0` | 较早移植 |
| `4A8C77` | DisplayClass_ProcessFoundation1_UnlimitBuffer | `10015340` | 等效：无固定基础缓冲区 (`selection_overlay`) |
| `4A8DD7` | DisplayClass_ProcessFoundation2_UnlimitBuffer | `100153B0` | 等效：无固定基础缓冲区 |
| `568411` | MapClass_AddContentAt_Foundation_P1 | `10015490` | equivalent: full foundation list (`occupancy::hidden_diagonal_cells`) |
| `568565` | MapClass_AddContentAt_Foundation_OccupyHeight | `10015420` | 等效项：精确覆盖单元重复数据删除 (`hidden_diagonal_cells`) |
| `568841` | MapClass_RemoveContentAt_Foundation_P1 | `10015520` | 等效：关于移除的完整基础列表 |
| `568997` | MapClass_RemoveContentAt_Foundation_OccupyHeight | `100154B0` | 等效：精确的重复数据删除、删除时签署的防护 (`decrement_guarded`) |
| `6563B0` | RadarClass_UpdateFoundationShapes_Custom | `10015580` | 等效：相同 (`radar_foundation_brush`) |
| `656584` | RadarClass_GetFoundationShape | `10015540` | 等效：从宽度/高度自定义雷达形状 (`radar_foundation_brush`) |
| `6D50FB` | sub_6D5030_CustomFoundation | `100155C0` | 较早移植 |
| `6D5573` | sub_6D5030_CustomFoundation | `100155C0` | 较早移植 |

### 房屋/Hooks.BasePlan.cpp <a id="househooksbaseplancpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `4F65BF` | HouseClass_CanAffordBase | `10023840` | 等效：不处理基本单元 (`ai_build_need`) |
| `5051E0` | HouseClass_FirstBuildableFromArray | `100238E0` | 等价：FindBuildable = `candidate_allowed` (`ai_buildable`) |
| `5054B0` | HouseClass_GenerateAIBuildList_EnsureSanity | `10023AF0` | 不适用：仅基本计划健全性日志 |
| `5055D8` | HouseClass_GenerateAIBuildList_SWAllowed | `10023B90` | 等效：战役游戏选项保持超级武器开启 (`base_plan_generation`) |
| `505B58` | HouseClass_GenerateAIBuildList_SkipManualCopy | `10023BD0` | 移植：整个列表副本（`recalc_base_plan`） |
| `505C34` | HouseClass_GenerateAIBuildList_FullAutoCopy | `10023B10` | 移植：从索引 0 开始的整个列表副本 |
| `505C95` | HouseClass_GenerateAIBuildList_CountExtra | `10023940` | 较早移植 |
| `505CF1` | HouseClass_GenerateAIBuildList_PadWithN1 | `10023B30` | 移植：用防御节点填充的简短计划，无平局 |
| `50610E` | HouseClass_FindPositionForBuilding_FixShipyard | `100238A0` | 等效：没有造船厂回答空单元格 (`naval_base_placement`) |
| `506306` | HouseClass_FindPlaceToBuild_Evaluate | `10023860` | ported: `AIInnerBase` picks the inner-base key (`ai_base_site::SiteKey::InnerBase`) |
| `5D705E` | MPGameMode_SpawnBaseUnit_BaseUnit | `10023C80` | 等效：没有基本单元跳过构建 (`scenario_bootstrap`) |
| `688B37` | MPGameModeClass_CreateStartingUnits_B | `10023BF0` | 不适用：Generate_Random_Units 仅在没有游戏模式对象的情况下运行 (0x686937)； VERA通过模式开始小规模战斗房屋 |

### House/Hooks.cpp <a id="househookscpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `441B30` | BuildingClass_Destroy_Refinery | `10023DA0` | ported: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4F62FF` | HouseClass_CTOR_FixNameOverflow | `10023FF0` | 等效：没有固定的 UIName 缓冲区 (`HouseUiName`) |
| `4F645F` | HouseClass_CTOR_FixSideIndices | `10024030` | 同等：对于任何指数，房屋都站在其国家一边（`resolve_house_side_index`）；地图屋在 ReadINI (0x500B40) 中再次采取行动 |
| `4F7870` | HouseClass_CanBuild | `10024090` | 较早移植 |
| `4F8440` | HouseClass_Update_TogglePower | `10024B40` | 较早移植 |
| `4F8B08` | HouseClass_Update_DamageDelay | `100247A0` | 较早移植 |
| `4F8C23` | HouseClass_Update_SilosNeededEVA | `10024AE0` | ported: the EVA line (`sim::house_eva`); residual: the `Message.SilosNeeded` text (presentation) |
| `4F8EBD` | HouseClass_Update_HasBeenDefeated | `10024990` | 较早移植 |
| `4F9610` | HouseClass_GiveTiberium_Storage | `10024290` | ported: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `4FC731` | HouseClass_DestroyAll_ReturnStructures | `10024150` | 较早移植 |
| `4FF563` | HouseClass_RegisterTechnoLoss_StatCounters_KeepAlive | `100245D0` | 较早移植 |
| `4FF71B` | HouseClass_RegisterTechnoGain_StatCounters_KeepAlive | `10024580` | 较早移植 |
| `500CC5` | HouseClass_InitFromINI_FixBufferLimits | `10024480` | 较早移植 |
| `504796` | HouseClass_AddAnger_MultiplayPassive | `10023FB0` | 移植：对战役之外的 MultiplayPassive 房屋没有愤怒 (`update_anger_nodes`) |
| `505360` | HouseClass_PrerequisitesForTechnoTypeAreListed | `10024520` | 较早移植 |
| `508C7F` | HouseClass_UpdatePower_Auxiliary | `10024650` | 较早移植 |
| `508D32` | HouseClass_UpdatePower_LocalDrain1 | `10024690` | 较早移植 |
| `508D4A` | HouseClass_UpdatePower_LocalDrain2 | `10024760` | 较早移植 |
| `508E66` | HouseClass_UpdateRadar_Battery | `10024780` | 较早移植 |
| `508EBC` | HouseClass_Radar_Update_CheckEligible | `10024550` | 较早移植 |
| `508F91` | HouseClass_SpySat_Update_CheckEligible | `10024620` | 较早移植 |
| `50965E` | HouseClass_CanInstantiateTeam | `100240D0` | 工厂仅在BuildLimit 内允许TaskForce 条目 |
| `522D75` | InfantryClass_Slave_UnloadAt_Storage | `10024B60` | ported: `sim::ares_tiberium_storage` (ares-tiberium.md) |
| `73E4A2` | UnitClass_Mi_Unload_Storage | `10024BC0` | ported: `sim::ares_tiberium_storage` (ares-tiberium.md) |

### 房屋/挂钩.100.cpp <a id="househooks100cpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `4FEA60` | HouseClass_AI_UnitProduction | `10023410` | 移植：带有签名 TechLevel 的 Harvester 分支，然后是 GetTypeToProduce 的 `RandomRanged(0, 99)` (`ai_unit_choice`) |
| `4FEEE0` | HouseClass_AI_InfantryProduction | `100233B0` | ported: GetTypeToProduce draw (`ai_unit_choice::pick`) |
| `4FF210` | HouseClass_AI_AircraftProduction | `10023350` | 移植：GetTypeToProduce 绘制 |

### House/Hooks.Queue.cpp <a id="househooksqueuecpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `443CCA` | BuildingClass_KickOutUnit_AircraftType | `10024D60` | ported: frees the aircraft slot (`production_queue::exit_produced_object`) |
| `444119` | BuildingClass_KickOutUnit_UnitType | `10024DC0` | 移植：通过单位自己的`Naval=`（相同）释放车辆或船只槽位 |
| `444131` | BuildingClass_KickOutUnit_InfantryType | `10024DA0` | 移植：释放步兵槽位（相同） |
| `44531F` | BuildingClass_KickOutUnit_BuildingType | `10024D80` | 不适用：无法访问，退出将 0x44531B 比较读取设置为 -1（位于 0x444F3F） |
| `4502F4` | BuildingClass_Update_Factory | `10024E00` | ported: serial AI queues under `AllowParallelAIQueues=no` (`factory_ai::parallel_start_allowed`, `RuleSet::serial_ai_queues_act`) |
| `4CA07A` | FactoryClass_AbandonProduction | `10024EE0` | ported: any factory's abandoned product frees its slot (`factory_lifecycle::settle_abandoned`) |
| `509140` | HouseClass_Update_Factories_Queues | `10025100` | 移植：建筑类型更新还刷新了战斗（防御）队列（`update_factory_queue`）；侧边栏重绘标志是演示 |
| `50B370` | HouseClass_ShouldDisableCameo | `10024F80` | 移植：替换每个调用者的 CheckBuildLimit（BuildLimitRemaining 减去队列，持有的对象计数一次，AirportBound 限制继续到 BuildLimit，一个可用的工厂） |
| `535DB6` | SetStructureTabCommandClass_Execute_Power | `10025150` | ported: the structure-tab hotkey asks a powered factory (`dispatch::ready_tab_factory`) |
| `535E76` | SetDefenseTabCommandClass_Execute_Power | `10025130` | ported: the defense-tab hotkey asks a powered factory (`dispatch::ready_tab_factory`) |
| `6A9822` | StripClass_Draw_Power | `100251D0` | ported: a finished building shows Ready only while `FindFactory(1, 1)` finds a powered factory (`SidebarProjectionState::factory_statuses`) |
| `6AB312` | SidebarClass_ProcessCameoClick_Power | `10025170` | ported: the cameo click asks `HouseExt::FindFactory(owner, type, 0, 1, 0, 1)` and ends silently with only unpowered factories (`dispatch::ready_cameo_factory`, `production::ares_object_factory`) |

### House/Hooks.Academy.cpp <a id="househooksacademycpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `413FD2` | AircraftClass_Init_Academy | `10023600` | 较早移植 |
| `442D1B` | BuildingClass_Init_Academy | `100236D0` | 较早移植 |
| `445905` | BuildingClass_Remove_Academy | `10023690` | 较早移植 |
| `446366` | BuildingClass_Place_Academy | `10023750` | 较早移植 |
| `448AB2` | BuildingClass_ChangeOwnership_Remove_Academy | `10023690` | 较早移植 |
| `4491D5` | BuildingClass_ChangeOwnership_Add_Academy | `10023650` | 较早移植 |
| `517D51` | InfantryClass_Init_Academy | `10023790` | 较早移植 |
| `735678` | UnitClass_Init_Academy | `100237C0` | 较早移植 |
| `74689B` | UnitClass_Init_Academy | `100237C0` | 较早移植 |

### House/Hooks.Firewall.cpp <a id="househooksfirewallcpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `6FF008` | TechnoClass_Fire_FSW | `10024C00` | 较早移植（火风暴链） |
| `6FF860` | TechnoClass_Fire_FSW | `10024C00` | 较早移植（火风暴链） |

### 房屋/身体.cpp <a id="housebodycpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `4F6532` | HouseClass_CTOR | `100230E0` | 不适用：HouseExt 分配；Ares之家状态住在`HouseState` |
| `4F7371` | HouseClass_DTOR | `10023100` | 不适用：HouseExt 版本 |
| `50114D` | HouseClass_InitFromINI | `10023140` | ported: a map house section's `Degrades=` (`HouseState::read_ares_degrades`), overriding the country's in the degrade update |
| `503040` | HouseClass_SaveLoad_Prefix | `10023230` | 不适用：ExtMap流前缀； VERA 序列化`HouseState` |
| `504069` | HouseClass_Load_Suffix | `10023160` | 不适用：ExtMap加载后缀 |
| `504080` | HouseClass_SaveLoad_Prefix | `10023230` | 不适用：ExtMap 流前缀 |
| `5046DE` | HouseClass_Save_Suffix | `10023270` | 不适用：ExtMap保存后缀 |

### HouseType/Hooks.cpp <a id="housetypehookscpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `48DA3B` | sub_48D1E0_PlayTaunt | `1001E400` | 先前移植（File.Taunt） |
| `4E3562` | Game_GetFlagSurface | `1001DCE0` | 较早移植 |
| `4E3792` | HTExt_Unlimit1 | `1001DD70` | 等效：国家/地区菜单没有 0..9 上限 (`country_choices`) |
| `4E38D8` | 加载玩家国家/地区字符串 | `1001DF10` | 等效：`MenuText.Status`（国家介绍） |
| `4E3A6A` | hWnd_PopulateWithCountryNames | `1001E2C0` | 较早移植 |
| `4E3A9C` | HTExt_Unlimit2 | `1001DD80` | 等效：无上限 |
| `4E3F31` | HTExt_Unlimit3 | `1001DD90` | 等效：无上限 |
| `4E412C` | HTExt_Unlimit4 | `1001DDA0` | 等效：无上限 |
| `4E41A7` | HTExt_Unlimit5 | `1001DDB0` | 等效：无上限 |
| `4FE782` | HouseClass_AI_BaseConstructionUpdate_PickPowerplant | `1001DDC0` | 较早移植 |
| `536438` | TauntCommandClass_Execute | `1001E290` | 较早移植（国家/地区演示：File.Taunt） |
| `553412` | LoadProgressMgr_Draw_LSFile | `1001DFD0` | 较早移植 |
| `5536DA` | LoadProgressMgr_Draw_LSName | `1001E010` | 较早移植 |
| `553A05` | LoadProgressMgr_Draw_LSSpecialName | `1001E070` | 较早移植 |
| `553D06` | LoadProgressMgr_Draw_LSBrief | `1001DF70` | 较早移植 |
| `69B670` | HTExt_PickRandom_AI | `1001DD30` | 等价：加权AI随机国家 |
| `69B774` | HTExt_PickRandom_Human | `1001DD50` | 等效：加权人类随机国家 (`skirmish_session`) |
| `6AA0CA` | StripClass_Draw_DrawObserverBackground | `1001E160` | 剩余：观察者脱衣舞艺术（ares-country-presentation.md：仅限库存图片） |
| `6AA164` | StripClass_Draw_DrawObserverFlag | `1001E1E0` | 残差：观察者带标志（相同） |
| `72B690` | LoadScreenPal_Load | `1001E0E0` | 较早移植 |
| `752B70` | 玩嘲讽 | `1001E130` | 先前移植（File.Taunt） |

### 步兵/Hooks.MakeInf.cpp <a id="infantryhooksmakeinfcpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `469C4E` | BulletClass_DetonateAt_DamageAnimSelected | `10025C90` | 残留：Phobos之外的子弹伤害动画 MakeInfantryOwner（休眠：没有零售 AnimList 动画具有 MakeInfantry）；其 -15 ZAdjust 等于 Explosion_Z_Adjust |
| `5183DE` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | 移植：paradrop InfantryVirus 所有者，不保留 SpawnsParticle (`emit_inline_virus_particle`) |
| `51849A` | InfantryClass_ReceiveDamage_DeathAnim | `10025D60` | 剩余：`DeathAnims=` 所有者：库存 DeathAnims 梯级未移植（零售时处于休眠状态） |
| `518575` | InfantryClass_ReceiveDamage_InfantryVirus1 | `10025EF0` | 移植：非人类步兵病毒所有者，相同 |
| `5185C8` | InfantryClass_ReceiveDamage_InfDeath | `10025DE0` | 较早移植 |
| `518698` | InfantryClass_ReceiveDamage_Anims | `10025D20` | ported: InfantryExplode owner (`InfantryDeathPostlude::commit`) |
| `5186F2` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植： FlamingInfantry 所有者 |
| `518755` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：触电动物所有者 |
| `5187BB` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：InfantryHeadPop 所有者 |
| `518821` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：步兵Nuked 所有者 |
| `51887B` | InfantryClass_ReceiveDamage_InfantryVirus2 | `10025F50` | 移植：步兵病毒所有者；调用者类型清除 Convert |
| `518A96` | InfantryClass_ReceiveDamage_InfantryMutate | `10025EB0` | 移植：MakeInfantryOwner 的 InfantryMutate 所有者 |
| `518B93` | InfantryClass_ReceiveDamage_Anims | `10025D20` | 移植：步兵野蛮所有者 |
| `6E232E` | ActionClass_PlayAnimAt | `10025C20` | 移植：TAction PlayAnimAt MakeInfantry 所有者 (`trigger_play_anim_at_waypoint`) |

### 步兵/Hooks.cpp <a id="infantryhookscpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `518434` | InfantryClass_ReceiveDamage_SkipDeathAnim | `10025640` | 剩余：驻守步兵跳过其死亡动画（驻防不保留） |
| `519D9C` | InfantryClass_UpdatePosition_MultiEngineer | `10025880` | 较早移植 |
| `519FAF` | InfantryClass_UpdatePosition_EngineerRepairsFriendly | `100257A0` | 较早移植 |
| `51A4D2` | InfantryClass_UpdatePosition_C4Ability | `10025730` | 移植：C4能力等级植物(`c4_plant`) |
| `51C325` | InfantryClass_IsCellOccupied_C4Ability | `10025580` | 移植：C4 能力等级进入 Sabotage 的建筑单元 (`object_entry`) |
| `51D799` | InfantryClass_PlayAnim_WaterSound | `100255F0` | 残余：水声仅适用于 AmphibiousDestroyer 外部运输（音频） |
| `51DF38` | InfantryClass_Remove | `10025660` | 剩余：驻军在 Limbo 上发布（仅Ares驻军向后指针；VERA 驻军拥有自己的占领者列表） |
| `51DFFD` | InfantryClass_Put | `10025620` | 残差：GarrisonedIn 在 Unlimbo 上发布（相同） |
| `51E5BB` | InfantryClass_GetActionOnObject_MultiEngineerA | `10025540` | 较早移植 |
| `51E5E1` | InfantryClass_GetActionOnObject_MultiEngineerB | `10025550` | 较早移植 |
| `51E635` | InfantryClass_GetActionOnObject_EngineerOverFriendlyBuilding | `10025420` | 较早移植 |
| `51EB48` | InfantryClass_GetActionOnObject_IvanGrinder | `100254B0` | ported: a Crazy Ivan over an allied Grinder answers Grind (mission Eaten) unless the force-fire key is down (`context_order::ares_ivan_grinds`) |
| `5201CC` | InfantryClass_UpdatePanic_ProneWater | `100256F0` | 移植：在海滩/水上不会出现恐慌 (`infantry_fear_turn`) |

### 步兵/Hooks.Doggie.cpp <a id="infantryhooksdoggiecpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `518CB3` | InfantryClass_ReceiveDamage_Doggie | `10025AD0` | 残留：狗狗受伤时恐慌（休眠） |
| `51ABD7` | InfantryClass_SetDestination_Doggie | `10025B00` | 残差：狗狗站起来动（休眠） |
| `51F628` | InfantryClass_Guard_Doggie | `10025960` | 残留：小狗坐在泰矿上（休眠：无零售`Doggie=yes`） |
| `5200C1` | InfantryClass_UpdatePanic_Doggie | `10025B50` | 残留物：小狗对泰矿的恐慌（休眠） |

### 步兵/Hooks.Saboteur.cpp <a id="infantryhookssaboteurcpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `519FF8` | InfantryClass_UpdatePosition_Saboteur | `100260D0` | 较早移植 |
| `51B2CB` | InfantryClass_SetTarget_Saboteur | `10026080` | 较早移植 |
| `51EE6B` | InfantryClass_GetActionOnObject_Saboteur | `10025FC0` | 较早移植 |
| `7004AD` | TechnoClass_GetActionOnObject_Saboteur | `100261F0` | 较早移植 |

### SWType/Hooks.cpp <a id="swtypehookscpp"></a>

| 钩 | 名称 | Ares.dll |处置 |
|---|---|---|---|
| `43BE50` | BuildingClass_DTOR_HasAnySW | `10034980` | equivalent: the destructor's Update_Owned_Supers already uses `provided_supers` (`world::lifecycle`) |
| `4463F0` | BuildingClass_Place_SuperWeaponAnimsA | `10034A60` | 较早移植 |
| `44656D` | BuildingClass_Place_SuperWeaponAnimsB | `10034AE0` | 等效：跳过库存第二个循环 (`open_super_weapon_anims`) |
| `4468F4` | BuildingClass_Place_AnnounceSW | `100349D0` | 较早移植 |
| `449716` | BuildingClass_Mi_Guard_HasFirstSW | `100349B0` | 残留：Mission_Guard 的 SuperWeapon 门未移植（休眠：零售中没有武装 SW 建筑） |
| `450F9E` | BuildingClass_ProcessAnims_SuperWeaponsA | `10034AF0` | 较早移植 |
| `451132` | BuildingClass_ProcessAnims_SuperWeaponsB | `10034B60` | 等效：跳过库存第二遍 |
| `457630` | BuildingClass_SWAvailable | `10034BB0` | 较早移植 |
| `457690` | BuildingClass_SW2Available | `10034B70` | 较早移植 |
| `4AC20C` | DisplayClass_LeftMouseButtonUp | `10034BF0` | ported: with the Ares superweapons on, an Ares action names the armed type, a stock action names it only when it is the armed type's `Action=`, and anything else names none (`commands::special_place_type`) |
| `4F9004` | HouseClass_Update_TrySWFire | `10034CD0` | 较早移植 |
| `4FAE72` | HouseClass_SWFire_PreDependent | `10034C90` | 较早移植 |
| `4FAF2A` | HouseClass_SWDefendAgainst_Aborted | `10034C70` | ported: a still-charged Super alerts no house (`superweapon::fire`) |
| `50CFAA` | HouseClass_PickOffensiveSWTarget | `10034C50` | ported: a cloaked rally target is skipped without its draw (`ai_fire::pick_best_rally_target`) |
| `653B3A` | RadarClass_GetMouseAction_CustomSWAction | `10034D00` | 较早移植 |
| `6A932B` | StripClass_GetTip_MoneySW | `10034F80` | 剩余：Money SW 工具提示文本（演示文稿） |
| `6A99B7` | StripClass_Draw_SuperDarken | `10034EF0` | 较早移植 |
| `6AAEDF` | SidebarClass_ProcessCameoClick_SuperWeapons | `10034DA0` | 较早移植 |
| `6AAF9D` | SidebarClass_ProcessCameoClick_SelectTarget | `10034D60` | 较早移植 |
| `6CB4D0` | SuperClass_SetOnHold | `10035750` | 较早移植 |
| `6CB70C` | SuperClass_Grant_InitialReady | `100354E0` | 较早移植 |
| `6CB7B0` | SuperClass_Lose | `10035610` | 较早移植 |
| `6CB920` | SuperClass_ClickFire | `10035130` | 较早移植 |
| `6CBCDE` | SuperClass_Update_Animation | `10035870` | 较早移植 |
| `6CBD6B` | SuperClass_Update_DrainMoney | `100358A0` | 较早移植 |
| `6CBD86` | SuperClass_Progress_Charged | `10035730` | 较早移植 |
| `6CBDD7` | SuperClass_AnnounceReady | `100350D0` | 较早移植 |
| `6CBF5B` | SuperClass_GetCameoChargeStage_ChargeDrainRatio | `10035420` | 较早移植 |
| `6CC053` | SuperClass_GetCameoChargeStage_FixFullyCharged | `100354C0` | 较早移植 |
| `6CC0EA` | SuperClass_AnnounceQuantity | `10035070` | 较早移植 |
| `6CC2B0` | SuperClass_NameReadiness | `100356A0` | 较早移植 |
| `6CC390` | SuperClass_Launch | `100355C0` | 较早移植 |
| `6CEE96` | SuperWeaponTypeClass_FindIndex | `10035A20` | 等效：自定义 SW `Type=` 名称在 SuperWeaponType 读取器中解析 |
| `6CEEB0` | SuperWeaponTypeClass_FindFirstOfAction | `100359A0` | 剩余：ICBM 板条箱还带有Ares核型 SW（休眠：零售 NukeSpecial 具有 Action=Nuke） |
| `6CEF84` | SuperWeaponTypeClass_GetAction | `10035A40` | 较早移植 |
| `6D49D1` | TacticalClass_Draw_TimerVisibility | `10035A80` | ported: `SW.TimerVisibility` (`AresSuperWeaponPresentation`) through IsTimerVisible `10032E80` (`sim::superweapon::ares_timer_visible`), asked before the timer lines (`app/presentation/super_timers.rs`) |
