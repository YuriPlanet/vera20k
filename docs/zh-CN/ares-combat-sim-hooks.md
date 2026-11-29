---
layout: default
title: "Ares战斗和模拟挂钩"
lang: zh-CN
---

# Ares战斗和模拟挂钩 <a id="ares-combat-and-simulation-hooks"></a>

[English](../ares-combat-sim-hooks.md) · **简体中文** · [Deutsch](../de/ares-combat-sim-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


这些是 2026-11-08 钩子通行证的Ares 3.0 战斗、模拟和 INI 钩子，之前的链没有引用过；当游戏玩Ares ([Ares](ares.md)) 时，每个版本都会使用它们。每一行都给出了 gamemd 钩子、Ares.dll 函数，以及 VERA20K 用它做什么：移植（Rust 引用了代码旁边的两个地址）、等效（引擎已经像钩子一样运行）、不适用或残留（以及它被保留的原因）。

## 移植 <a id="ported"></a>

|钩| Ares.dll |名称 |哪里 |
|---|---|---|---|
| `0x4895B8` | 100531F0 | DamageArea_CellSpread1 | `sim::combat::cell_spread::area_damage_cells` |
| 0x4895C7 | `10053250` | DamageArea_CellSpread2 |相同|
| `0x4899BE` | 10053270 | DamageArea_CellSpread3 |相同|
| `0x4456E5` | 10053D80 | BuildingClass_UpdateConstructionOptions_ExcludeDisabled | BuildingClass_UpdateConstructionOptions_ExcludeDisabled | `sim::production::production_tech` |
| 0x6FD438 | `100563A0` |技术类_FireLaser | `sim::combat::laser::create` |
| 0x7187DA | `10037BC0` | TeleportLocomotionClass_Unwarp_PreventSelfCrush | TeleportLocomotionClass_Unwarp_PreventSelfCrush | `sim::movement::teleport_chrono` |
| 0x7188F2 | `10037BE0` | TeleportLocomotionClass_Unwarp_SinkJumpJets | TeleportLocomotionClass_Unwarp_SinkJumpJets | TeleportLocomotionClass_Unwarp_SinkJumpJets相同|
| `0x446AAF` | 10036860 | BuildingClass_Place_SkipFreeUnits | BuildingClass_Place_SkipFreeUnits `sim::building_art`（盛大开幕）|
| `0x4444E2` | 100415E0 | BuildingClass_KickOutUnit_FindAlternateKickout | BuildingClass_KickOutUnit_FindAlternateKickout | BuildingClass_KickOutUnit_FindAlternateKickout | `sim::production::production_queue` |
| 0x65DBB3 | `1003A340` | TeamTypeClass_CreateInstance_Plane | `sim::team_script_vm::reinforcements` |
| 0x469EBA | `1001A090` | BulletClass_DetonateAt_`Splits` | BulletClass_DetonateAt_Splits `sim::combat::airburst` (ares_emit) | `sim::combat::airburst` (ares_emit) | sim::combat::airburst (`ares_emit`)
| 0x468EB9 | `1001A7E0` | BulletClass_Fire_SplitsA | `ProjectileType::airburst_arm`（冲击梯）|
| `0x468FFA` | 1001A810 | BulletClass_Fire_SplitsB |相同（`world_receiver`集群门）|
| `0x5D7163` | 1001F220 | MPGameMode_SpawnStartingUnits_Types | MPGameMode_SpawnStartingUnits_Types | MPGameMode_SpawnStartingUnits_Types `sim::scenario_bootstrap::starting_unit_candidates_for_country` |
| 0x5D7337 | `1001F200` | MPGameMode_SpawnStartingUnits_NoInfantry | MPGameMode_SpawnStartingUnits_NoInfantry | MPGameMode_SpawnStartingUnits_NoInfantry | MPGameMode_SpawnStartingUnits_NoInfantry | `sim::scenario_bootstrap`（起始单元循环）|
| `0x5D6D9A` | 1001EE10 | MPGameModeClass_CreateStartingUnits_UnitCost | MPGameModeClass_CreateStartingUnits_UnitCost | `sim::scenario_bootstrap::starting_unit_budget` |
| 0x417E16 | `1004C8B0` | AircraftClass_GetActionOnObject_Dock | AircraftClass_GetActionOnObject_Dock | `Simulation::entry_click_action`（飞机臂）|
| `0x4CDE64` | 1004D930 | FlyLocomotionClass_sub_4CD600_HunterSeeker_Ascent | FlyLocomotionClass_sub_4CD600_HunterSeeker_Ascent `sim::movement::fly_height::FlyRuntime::step_height` |
| 0x4CDF54 | `1004DA20` | FlyLocomotionClass_sub_4CD600_HunterSeeker_Descent | FlyLocomotionClass_sub_4CD600_HunterSeeker_Descent相同|
| `0x4CE85A` | 1004D8A0 | FlyLocomotionClass_UpdateLanding | FlyLocomotionClass_UpdateLanding | FlyLocomotionClass_UpdateLanding | FlyLocomotionClass_UpdateLanding `sim::world::fly_landing` (`ares_hunter_seeker_reacquire`) | sim::world::fly_landing (ares_hunter_seeker_reacquire) | `sim::world::fly_landing` (ares_hunter_seeker_reacquire)
| `0x4CCB84` | 1004D7A0 | FlyLocomotionClass_ILocomotion_Process_HunterSeeker | FlyLocomotionClass_ILocomotion_Process_HunterSeeker `sim::hunter_seeker`（`ares_hunter_seeker_process`，来自fly_process）|
| `0x4CD9C8` | 1004DA90 | FlyLocomotionClass_sub_4CD600_HunterSeeker_UpdateTarget | FlyLocomotionClass_sub_4CD600_HunterSeeker_UpdateTarget | `sim::hunter_seeker` (`ares_hunter_seeker_update_target`) | sim::hunter_seeker (ares_hunter_seeker_update_target) | `sim::hunter_seeker` (ares_hunter_seeker_update_target)
| `0x4CF3D0` | 1004DC30 | FlyLocomotionClass_sub_4CEFB0_HunterSeeker | FlyLocomotionClass_sub_4CEFB0_HunterSeeker `sim::hunter_seeker` (`ares_hunter_seeker_height`, _detonate) |
| `0x4D8D95` | 1004E050 | FootClass_UpdatePosition_HunterSeeker | FootClass_UpdatePosition_HunterSeeker | `sim::movement::per_cell` (`ares_hunter_seeker_parting_strike`) | sim::movement::per_cell (ares_hunter_seeker_parting_strike) | sim::movement::per_cell (ares_hunter_seeker_parting_strike)
| `0x5D7048` | 1001F0B0 | MPGameMode_SpawnBaseUnit_BuildConst | MPGameMode_SpawnBaseUnit_BuildConst | `sim::scenario_bootstrap::ares_place_starting_construction_yard` |
| 0x5D6F61 | `1001ED60` | MPGameModeClass_CreateStartingUnits_BaseCenter | MPGameModeClass_CreateStartingUnits_BaseCenter | MPGameModeClass_CreateStartingUnits_BaseCenter `sim::scenario_bootstrap::ares_settle_starting_construction_yards` |
| 0x5F4FF9 | `1004F470` | | ObjectClass_Put_IsFlammable | `TerrainObjectState::joins_logic_on_unlimbo` |
| 0x71B99E | `1004F4E0` | TerrainClass_ReceiveDamage_ForestFire | TerrainClass_ReceiveDamage_ForestFire | `sim::combat::world_receiver::commit_terrain` |
| 0x71C5D2 | `1004F4B0` | TerrainClass_Ignite_IsFlammable | TerrainClass_Ignite_IsFlammable | `sim::terrain_fire` (`terrain_catch_fire`) | sim::terrain_fire (terrain_catch_fire) | `sim::terrain_fire` (terrain_catch_fire)
| `0x71C7C2` | 1004F530 | TerrainClass_Update_ForestFire | `sim::terrain_fire`（`ares_spread_forest_fire`，来自terrain_spawn）|
| `0x6FF5F5` | 10056E60 | TechnoClass_Fire_OtherWaves（激光臂）| `sim::combat::world_fire`（火尾）； sim::wave | 中的波浪类型
| `0x75FA29` | 10057080 | WaveClass_Draw_Colors | WaveClass_Draw_Colors | `app::presentation::fire_effects::ares_wave_blend`，现在也适用于激光 |
| `0x760BC2` | 10057000 | WaveClass_Draw2 | `render::terrain_surface_lines`（模式 11 下的激光像素）|
| `0x760DE2` | 10057040 | WaveClass_Draw3 |相同|
| `0x7609E3` | 10057120 | WaveClass_Draw_NodLaser_详细信息 | `app::presentation::fire_effects::build_weapon_wave_draws`（绘制每条激光）|
| `0x686D7F` | 1002F680 | INIClass_ReadScenario_CacheSP | INIClass_ReadScenario_CacheSP | `CampaignLoadingMetadata::load_text_color`（MISSIONMD `LoadScreenText.Color`，默认为文件名的`SOV`/YUR/TUT前缀）；如果没有 MISSIONMD，静电会保留Ares中较早场景的颜色，而 VERA 中的库存颜色则保持不变。
| `0x642B36` | 1002F870 | ProgressScreenClass_GetLoadTextColor | `app::loading::pump`：活动标题和简报采用该方案（如果存在）|
| `0x642B91` | `1002F870` | ProgressScreenClass_GetSideColor | `NativeLoadingScreenState::resolve_player_colors`：观察者浅灰色测试后国家的`LoadScreenText.Color`（早期0x6847B7读取）|
| `0x715320` | 10041DC0 | TechnoTypeClass_LoadFromINI_EarlyReader | TechnoTypeClass_LoadFromINI_EarlyReader | TechnoTypeClass_LoadFromINI_EarlyReader `WaterImage=`，读入`rules::native_processing::pass_techno`；其 VXL 和 SHP 抽签结果为 `app::presentation::instances` (0x73B4A0, `0x73C5FC`) |

- 区域伤害使Ares的`CellSpreadEnumerator`超过库存范围`ftol(CellSpread + 0.99)`，上限为0x100。对于带 1..10，单元格是`(-1,-1)` 在(1,-1) 之前访问过的库存表；带 11 丢失股票表的重复 `(-3,11)`；负带什么也不走。
- `LaserThickness=` (WeaponTypeExt `+0x64`, -1) 被读取。 SpawnLaser 将其置于 1 以上。FireAt 的Ares手臂（`100563D0`、钩子0x6FF4DE）现在设置每个宽度：建筑物的梁是厚度或 3（受支持的棱镜塔然后添加其强度），任何其他发射器的厚度是厚度（受支持高于 3）或 2，无论其颜色如何。棱镜支撑梁 (`10016490`) 采用非负厚度。
- 建筑物的自由单位 (`FreeUnit=`) 仅来自到达该街区的第一个地方，因此Ares的 ChronoWarp 移除并放回的建筑物不会提供第二个收割机。该标志是 BuildingExt `+0xC`，已保存并散列。
- 一家繁忙的工厂将其产品与生产者的 `Factory=` 和 Naval= 一起传递到另一栋建筑，其类型为产品 `CanBeBuiltAt`（1003D9A0，现在是 FindFactory 使用的一个助手），而不是仅使用相同的类型。
- Droppod 团队的载体是主拥有者的 `GetParadropPlane`（1001BCB0：国家，然后是 Side `ParaDrop.Aircraft=`，然后是 PDPLANE），与 ParaDrop 超级武器使用的助手相同。
- TS 激光波：通过 FireAt 的激光、螺栓和两个辐射臂且没有 `IsMagBeam=` 的武器，通过 CreateWave 创建 `Wave.IsBigLaser=` 的类型 2 或 `Wave.IsLaser=` 的类型 1 (WeaponTypeExt `+0x3A`/+0x39)，即使发射者已经链接了一个波；新浪潮占据了链接。构造函数的 Draw_NonMagnetic (`0x761640`) 将两个端点彼此移动 5%（binary32 1.05，无 +50 Z）并获取类型的角（Laser 34 沿和 44 跨，BigLaser 27 和 34）；激光开始完全绘制（dFront 1.0，nLaserIntensity 160），其一个 Update_Wave 在 Ares 范围和反转规则下记录细胞。 WaveClass_Update (`100571A0`) 再也不会更新激光：每一帧它的 AmbientDamage 都会击中这些细胞，然后强度下降 6，波离开 32 以下，因此它会在 22 帧上损坏。客户端填充其六点多边形，根据强度使红色和蓝色变亮（Draw_Laser `0x7609E0`，使用Ares中武器的颜色修改WaveColor）。
- 空爆和分裂：读取 BulletTypeExt Splits、`RetargetSelf`、`RetargetAccuracy`、AirburstSpread 和 `AroundTarget` (+0x1C..`+0x30`)，`Airburst= or `Splits=`` 占据冲击梯的空爆臂。尾部将一个 `CreateBullet` 子项（伤害、弹头、速度、`Bright=`、`ProjectileRange=`）发送到爆发的 `AirburstSpread=` 内的每个地图单元（周围的 9 个默认为 1.5；零售版唯一的 `Airburst=` 射弹，`[V3AirburstP]`，没有武器发射），或者在附近的 Technos（CanAffectHouse，下）发送 Splits= `Cluster=` 子项1280 个轻子，`AA=` 用于飞机）和随机细胞，由`RetargetAccuracy=` 重新定位。每个孩子为其掉落向量绘制一个场景`RandomRanged(0, 31)`（`launch::ares_airburst_launch_velocity`，YRpp Math::sin 称之为游戏的正弦表）。
- `StartInMultiplayer.Types`（CountryExt `+0x1C0`，TechnoTypeClass::Find 上的 NullableVector，在 `.WithConst` 之前读取，不继承）：房屋所属国家的一组列表是按列表顺序排列的起始单位候选者，仅限单位和步兵类型，没有AllowedToStartInMultiplayer、Owner、tech-level 或 BaseUnit 过滤器。仅其他类型的列表是股票双空拒绝（`0x5D72AB`）；没有解决的清单会返回成功（`0x5D743E`），因此房子不会产生任何东西，并被记​​入其全部预算。如果没有步兵候选人，房子总是会吸引车辆。未定价的预算是非被动国家列出的单位/步兵类型的集合加上未列出国家拥有的游戏技术级别中的AllowedToStartInMultiplayer类型的平均值，BaseUnit以无符号算术擦除。
- 飞机库行下降`UnitRepair=`门：人类玩家的飞机在建筑物上空，其`Dock=`列出答案，当建筑物有空闲或自己的接触槽，没有第一位乘客（`+0x118`，TechnoClass `Passengers.FirstPassenger`，如`BuildingClass::Receive_Radio 0x43C2D0`键入）并且其CAN_LOAD为ROGER时，输入，否则NoEnter；任何其他建筑物保留选择。现在，鹞式战斗机只需点击一下即可进入自己的空军司令部。
- `HunterSeeker=` 苍蝇在起飞时以 `HunterSeeker.EmergeSpeed` 爬升，否则以 `.AscentSpeed` 爬升，并且（当不是运输船时）以 `.DescentSpeed` 下降，每个值均受剩余距离限制并回落至 `[General]` 值。它永远不会着陆：它的着陆回调会在没有目标时获取目标，一旦成功，就会停止着陆，爬回该类型的飞行高度，取消其第一次接触和攻击。
- 铁幕下的时空扭曲者不再在其着陆单元上挤压自己。在水瓷砖上，因缺电而离线的单元不会漂浮，`SpeedType=Hover` JumpJet= 单元在没有进入测试的情况下会下沉（`0x718A66`）。

## 相等的 <a id="equivalent"></a>

|钩| Ares.dll |名称 |原因 |
|---|---|---|---|
| `0x70CEA0` | 10054310 | TechnoClass_EvalThreatRating_Verses1 |威胁分数为`WarheadType::interaction`，Ares诗句表(`sim::combat::greatest_threat`) |
| 0x70CF45 | `100542E0` | TechnoClass_EvalThreatRating |相同|
| `0x76110B` | 10057180 | WaveClass_RecalculateAffectedCells_Clear | WaveClass_RecalculateAffectedCells_Clear | WaveClass_RecalculateAffectedCells_ClearAres将计数清零而不是释放； `Vec::clear` (sim::wave) | Vec::clear (`sim::wave`) | Vec::clear (`sim::wave`)
| 0x483226 | `1005F970` | CellClass_CrateBeingCollected_Firepower2 |与板条箱乘数一起移植（`sim::crates::effects`）；将震级存储到 1.0 槽中是库存产品 |
| `0x523932` | 10041890 | InfantryTypeClass_CTOR_Initialize | 步兵类型类_CTOR_初始化将库存构造函数未设置的序列声场归零； Rust 序列开始归零 |
| `0x72FA1A` | 1002FA50 | Sides_MixFileYuriFiles1 | `Sidebar.YuriFileNames` 在`render::sidebar_chrome`（`SidebarArtNames::for_yuri`，与兄弟姐妹1002FA60/`1002FA70`）中选择RADARY/BKGD*Y |
| `0x6FFF9E` | 10056D70 | TechnoClass_GetActionOnObject_IvanBombsB | TechnoClass_GetActionOnObject_IvanBombsB |跳过枪托的自爆梯级； `Simulation::bomb`_detonate`_action` 在其位置回答 Ares 谓词 |
| `0x643BB9` | 1002F890 | ProgressScreenClass_UpdateSingleProgressBar | ProgressScreenClass_UpdateSingleProgressBar |活动仪表行不显示颜色方案：DrawFill `0x643400` 通过 +0x74 处的 SPLDBR 转换进行绘制，`+0x71` 在模式 0 下不绘制轮廓，并且标签为空 (`app::loading::pump::render`) |
| 0x55403D | `1002F850` | LoadProgressMgr_Draw_SkipShadowOnNullString3 | LoadProgressMgr_Draw_SkipShadowOnNullString3 |在每个构建中，加载文本绘制仅在布局字形后面添加其支持（`app::loading::pump::render`）；库存混合了一个空`GUI:LoadingEx`下的盒子 |

## 不适用 <a id="not-applicable"></a>

|钩| Ares.dll |名称 |原因 |
|---|---|---|---|
| `0x5BE974` | 100079D0 | MouseClass_GetCursorFirstFrame | MouseClass_GetCursorFirstFrame |表读取器仅服务于 `Tactical::DrawWaypointPaths`，其 YR 路径始终为空 (`render::cursor_atlas`) |
| 0x5BE994 | `10007A50` | MouseClass_GetCursorFrameCount | MouseClass_GetCursorFrameCount |相同|
| `0x4F8F54` | 1002F610 | HouseClass_Update_SlaveMinerCheck | HouseClass_Update_SlaveMinerCheck |在 3.0 中无法访问：HasBeenDefeated (`10024990`, hook 0x4F8EBD) 总是返回到 `0x4F8F87`，超过它 |
| `0x474DEE` | 10067700 | INIClass_GetFoundation | INIClass_GetFoundation |仅包含无效值的调试日志 |
| `0x474E8E` | 10067740 | INIClass_GetMovementZone | INIClass_GetMovementZone |相同|
| `0x477007` | 10067760 | INIClass_GetSpeedType | INIClass_GetSpeedType |相同|

## 残差 <a id="residual"></a>

|钩| Ares.dll |名称 |原因 |
|---|---|---|---|
| `0x5227A3` | 1002F9C0 |侧面_伪装 | `InfantryClass::ClearDisguise` (0x522780) 的 PermaDisguise 分支没有 Rust 调用者（损坏显示仅允许非 PermaDisguise 类型）；移植相同功能的构造臂`0x6F422F` |
| 0x4016F0 | `1005AF20` | IDXContainer_LoadSample | IDXContainer_LoadSample | Ares 松散 WAV 样本和额外音频包 (`Misc/Audio.cpp`)；客户端音频两者都没有|

2026-11-08后续通道移植机制说明：
- `.WithConst`：院子是房子可以建造的第一个`[AI] BuildConst=`建筑；它是通过 ForceMission(Guard)ed (Assign_Mission, vt+0x1F0) 构建的，BaseSpawnCell 将一个单元向左移动，以形成超过 2 个基础的基础，并且计算机房运行半码部署的 AI，现在有一个助手（`Simulation::refresh_ai_base_after_deploy`、0x00505180 加节点 0、BasePlan 中心和三个锁存器）与 `deploy_mcv` 在其基本单元共享。然后，库存放置将院子放在该牢房或附近。 BaseCenter 然后 QueueMission(Construction, 1)s，并且在放置范围内，在房屋的每个 ConYard 中输入 Enter_Idle_Mode(0, 1)s，基地打开或关闭。跟踪构建：院子在其 Unlimbo 期间打开，在此之前 Unlimbo 自己的 Enter_Idle_Mode(1, 1) 排队施工。人类在其单元格中打开：Mark (`0x0043F180`) 到达 CellClass::AddContent，其 DiscoveredBy(PlayerPtr) (`0x0047E9DC`) 在活动之外运行，而 Building DiscoveredBy (`0x0044D5D0`) 承认人类的建筑物具有强制守卫电流且没有任何排队。计算机在其所有者发现时打开（`0x00440E76`），其当前任务是强制守卫。打开设置就绪字节(`+0x6DD`)； BaseCenter 的 QueueMission 开始构建，第一个 Update 的 Mission_Construction 重新启动构建，剩余的就绪字节让 Update 的第二个就绪检查 (`0x0043FF91`) 启动排队的 Guard，因此 Mission_Construction 的完成状态永远不会运行。早些时候的一份报告显示，一个人的院子关闭了；它的测试按照活动发现规则运行。
- 地形火灾：`TerrainObjectState` 上的 IsOnFire (`+0xCC`)，设置后保存并散列。树拥有它的火动画（`AnimObject::owner_terrain`，绝对存储，因为树永远不会移动）； SetOwnerObject 的最后一个分离回调是 Finish_Fire_Death，指针到期将它们分离，致命臂清除它们的循环 (ClearLoopsForOwner `0x00422B80`)。读取Sparky=（WarheadTypeClass+0x14A）、`TreeFire=` 和`TreeFlammability=`（规则+0x588，构造函数0.1）。残差：Finish_Fire_Death 的零生命树崩溃无法到达（在同一调用中致命一击 UnInits 树）；展开在整个舞台步骤之后运行，而不是在 IsAnimated 绘制之后运行，这仅对于到达该帧中点的动画易燃非生成器树有所不同；缺少的 `TreeFire=` 条目不会在未检查本机索引的情况下构建任何动画。
- 库存查找：当房屋没有任何一种起始单元候选时，gamemd 的 `GenerateStartingUnits` (0x5D70F0) 返回 false，其调用者 `Generate_Starting_Units` (0x5D6D80，`0x5D6F77` 之后的 vt+0xCC 调用) 立即返回，因此后面的房屋既没有单位也没有积分；维拉只跳过那所房子。

## 测试 <a id="tests"></a>

`StartInMultiplayer.WithConst` 有`ares_start_with_const_places_a_construction_yard_for_the_base_unit` (sim::scenario_bootstrap)；地形火`ares_a_sparky_hit_sets_a_flammable_tree_alight_until_its_fire_anim_ends`和ares_a_burning_tree_spreads_to_its_flammable_neighbours (sim::terrain_fire)； HunterSeeker 步骤`ares_hunter_seeker_detonates_and_descends_inside_its_proximities` (sim::hunter_seeker)。 `StartInMultiplayer.Types`有`ares_start_in_multiplayer_types_replace_the_starting_candidates`和ares_start_in_multiplayer_types_enter_the_unit_cost_average (`sim::scenario_bootstrap`)；码头行`ares_a_harrier_enters_its_listed_dock_and_keeps_select_elsewhere`（sim::world::passenger_entry_tests，零售），它取​​代了服务站上空的喷气式飞机回答NoEnter的库存零售检查； HunterSeeker 航班`ares_hunter_seeker_climbs_and_descends_at_its_speeds` (sim::movement::fly_height) 和`ares_hunter_seeker_skips_the_landing_callback` (sim::world::fly_landing)。

激光波有`ares_laser_wave_damages_its_cells_on_each_update_until_it_fades`（sim::world::world_tests，零售）和`laser_wave_constructor_extends_its_beam_and_takes_its_type_size`（sim::wave）。

Ares空爆具有 `ares_airburst_sends_one_child_to_each_cell_within_the_spread` 和 `ares_splits_send_cluster_children_to_nearby_technos_or_random_cells` (sim::combat::airburst)，取代了Ares没有尾巴的旧检查。 Ares 取代了两个现有的原生比较：band-11 细胞传播预言机和繁忙工厂重定向行仅在没有 Ares 的情况下运行，并且激光出生语料库在 Ares 下跳过其宽度和支持检查。 Ares 行为旁边有自己的测试（`ares_area_damage_walks_the_cell_spread_enumerator_ring_order`、`ares_busy_factory_exit_takes_another_type_that_can_build_the_product`、ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths）。

