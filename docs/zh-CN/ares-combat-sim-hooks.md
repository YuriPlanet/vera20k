---
layout: default
title: "Ares 战斗与模拟钩子"
lang: zh-CN
---

# Ares 战斗与模拟钩子

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这些是 2026-11-08 那轮钩子梳理中 Ares 3.0 的战斗、模拟与 INI 钩子，此前没有任何链引用过；当游戏按 Ares 运行时，每个构建都会采用它们（[Ares](ares.md)）。每一行给出 gamemd 钩子、Ares.dll 函数，以及 VERA20K 对它的处理：已移植（Rust 在代码旁引用两个地址）、等效（引擎的行为已与钩子一致）、不适用，或残留（并给出保留的原因）。

## 已移植

| 钩子 | Ares.dll | 名称 | 位置 |
|---|---|---|---|
| `0x4895B8` | `100531F0` | DamageArea_CellSpread1 | `sim::combat::cell_spread::area_damage_cells` |
| `0x4895C7` | `10053250` | DamageArea_CellSpread2 | 相同 |
| `0x4899BE` | `10053270` | DamageArea_CellSpread3 | 相同 |
| `0x4456E5` | `10053D80` | BuildingClass_UpdateConstructionOptions_ExcludeDisabled | `sim::production::production_tech` |
| `0x6FD438` | `100563A0` | TechnoClass_FireLaser | `sim::combat::laser::create` |
| `0x7187DA` | `10037BC0` | TeleportLocomotionClass_Unwarp_PreventSelfCrush | `sim::movement::teleport_chrono` |
| `0x7188F2` | `10037BE0` | TeleportLocomotionClass_Unwarp_SinkJumpJets | 相同 |
| `0x446AAF` | `10036860` | BuildingClass_Place_SkipFreeUnits | `sim::building_art` (Grand_Opening) |
| `0x4444E2` | `100415E0` | BuildingClass_KickOutUnit_FindAlternateKickout | `sim::production::production_queue` |
| `0x65DBB3` | `1003A340` | TeamTypeClass_CreateInstance_Plane | `sim::team_script_vm::reinforcements` |
| `0x469EBA` | `1001A090` | BulletClass_DetonateAt_Splits | `sim::combat::airburst` (`ares_emit`) |
| `0x468EB9` | `1001A7E0` | BulletClass_Fire_SplitsA | `ProjectileType::airburst_arm`（冲击梯） |
| `0x468FFA` | `1001A810` | BulletClass_Fire_SplitsB | 相同（`world_receiver` 的集束门） |
| `0x5D7163` | `1001F220` | MPGameMode_SpawnStartingUnits_Types | `sim::scenario_bootstrap::starting_unit_candidates_for_country` |
| `0x5D7337` | `1001F200` | MPGameMode_SpawnStartingUnits_NoInfantry | `sim::scenario_bootstrap`（起始单位循环） |
| `0x5D6D9A` | `1001EE10` | MPGameModeClass_CreateStartingUnits_UnitCost | `sim::scenario_bootstrap::starting_unit_budget` |
| `0x417E16` | `1004C8B0` | AircraftClass_GetActionOnObject_Dock | `Simulation::entry_click_action`（Aircraft 分支） |
| `0x4CDE64` | `1004D930` | FlyLocomotionClass_sub_4CD600_HunterSeeker_Ascent | `sim::movement::fly_height::FlyRuntime::step_height` |
| `0x4CDF54` | `1004DA20` | FlyLocomotionClass_sub_4CD600_HunterSeeker_Descent | 相同 |
| `0x4CE85A` | `1004D8A0` | FlyLocomotionClass_UpdateLanding | `sim::world::fly_landing` (`ares_hunter_seeker_reacquire`) |
| `0x4CCB84` | `1004D7A0` | FlyLocomotionClass_ILocomotion_Process_HunterSeeker | `sim::hunter_seeker` (`ares_hunter_seeker_process`，由 `fly_process` 调用) |
| `0x4CD9C8` | `1004DA90` | FlyLocomotionClass_sub_4CD600_HunterSeeker_UpdateTarget | `sim::hunter_seeker` (`ares_hunter_seeker_update_target`) |
| `0x4CF3D0` | `1004DC30` | FlyLocomotionClass_sub_4CEFB0_HunterSeeker | `sim::hunter_seeker` (`ares_hunter_seeker_height`、`_detonate`) |
| `0x4D8D95` | `1004E050` | FootClass_UpdatePosition_HunterSeeker | `sim::movement::per_cell` (`ares_hunter_seeker_parting_strike`) |
| `0x5D7048` | `1001F0B0` | MPGameMode_SpawnBaseUnit_BuildConst | `sim::scenario_bootstrap::ares_place_starting_construction_yard` |
| `0x5D6F61` | `1001ED60` | MPGameModeClass_CreateStartingUnits_BaseCenter | `sim::scenario_bootstrap::ares_settle_starting_construction_yards` |
| `0x5F4FF9` | `1004F470` | ObjectClass_Put_IsFlammable | `TerrainObjectState::joins_logic_on_unlimbo` |
| `0x71B99E` | `1004F4E0` | TerrainClass_ReceiveDamage_ForestFire | `sim::combat::world_receiver::commit_terrain` |
| `0x71C5D2` | `1004F4B0` | TerrainClass_Ignite_IsFlammable | `sim::terrain_fire` (`terrain_catch_fire`) |
| `0x71C7C2` | `1004F530` | TerrainClass_Update_ForestFire | `sim::terrain_fire` (`ares_spread_forest_fire`，由 `terrain_spawn` 调用) |
| `0x6FF5F5` | `10056E60` | TechnoClass_Fire_OtherWaves（激光分支） | `sim::combat::world_fire`（FireAt 尾部）；波类型在 `sim::wave` |
| `0x75FA29` | `10057080` | WaveClass_Draw_Colors | `app::presentation::fire_effects::ares_wave_blend`，现在也用于激光 |
| `0x760BC2` | `10057000` | WaveClass_Draw2 | `render::terrain_surface_lines`（模式 11 下的一个激光像素） |
| `0x760DE2` | `10057040` | WaveClass_Draw3 | 相同 |
| `0x7609E3` | `10057120` | WaveClass_Draw_NodLaser_Details | `app::presentation::fire_effects::build_weapon_wave_draws`（每道激光都会绘制） |
| `0x686D7F` | `1002F680` | INIClass_ReadScenario_CacheSP | `CampaignLoadingMetadata::load_text_color`（MISSIONMD 的 `LoadScreenText.Color`，缺省按文件名的 `SOV`/`YUR`/`TUT` 前缀）；没有 MISSIONMD 时，Ares 的静态变量保留上一个场景的颜色，VERA 则用原版颜色 |
| `0x642B36` | `1002F870` | ProgressScreenClass_GetLoadTextColor | `app::loading::pump`：战役标题与简报在配色存在时采用它 |
| `0x642B91` | `1002F870` | ProgressScreenClass_GetSideColor | `NativeLoadingScreenState::resolve_player_colors`：观察者 LightGrey 测试之后使用国家的 `LoadScreenText.Color`（早期 `0x6847B7` 读取） |
| `0x715320` | `10041DC0` | TechnoTypeClass_LoadFromINI_EarlyReader | `WaterImage=`，在 `rules::native_processing::pass_techno` 中读取；其 VXL 与 SHP 绘制在 `app::presentation::instances`（`0x73B4A0`、`0x73C5FC`） |

- 区域伤害让 Ares 的 `CellSpreadEnumerator` 按原版范围 `ftol(CellSpread + 0.99)` 行走，上限 0x100。带 1..10 时，单元格与原版表相同，只是 `(-1,-1)` 先于 `(1,-1)` 访问；带 11 会丢掉原版表中重复的 `(-3,11)`；负带则一个都不走。
- `LaserThickness=`（WeaponTypeExt `+0x64`，默认 -1）会被读取，SpawnLaser 在大于 1 时采用它。FireAt 的 Ares 分支（`100563D0`、钩子 `0x6FF4DE`）现在会设定所有宽度：建筑的梁取厚度值，没有则取 3（受支援的棱镜塔随后再加上它的 Intensity）；其他发射者的梁取厚度值（受支援时须大于 3），没有则取 2，与颜色无关。棱镜支援梁（`10016490`）取非负厚度。
- 建筑的免费单位（`FreeUnit=`）只来自第一个走到该代码块的 Place，因此被 Ares 的 ChronoWarp 移走再放回的建筑不会再送出一台收割机。该标志是 BuildingExt `+0xC`，会被保存并参与哈希。
- 繁忙的工厂会把产品交给另一座建筑：该建筑带有生产者的 `Factory=` 与 `Naval=`，且其类型能被产品 `CanBeBuiltAt`（`1003D9A0`，现在与 FindFactory 的用法共用一个辅助函数）；不再只认同一类型。
- DropPod 小队的运输机取领头所有者的 `GetParadropPlane`（`1001BCB0`：先 Country，再阵营的 `ParaDrop.Aircraft=`，最后 PDPLANE），与 ParaDrop 超级武器用的是同一个辅助函数。
- TS 激光波：若武器走过了 FireAt 的激光、螺栓与两个辐射分支，且没有 `IsMagBeam=`，就通过 CreateWave 创建一个 WaveClass——`Wave.IsBigLaser=` 为类型 2，`Wave.IsLaser=` 为类型 1（WeaponTypeExt `+0x3A`/`+0x39`）——即使发射者已经链接了一道波；新波会接管该链接。构造函数的 Draw_NonMagnetic（`0x761640`）把两个端点各自越过对方 5%（binary32 1.05，不加 +50 Z），并采用类型的角点（Laser 纵向 34、横向 44，BigLaser 27 与 34）；激光一开始就完全绘制（dFront 1.0、nLaserIntensity 160），它的唯一一次 Update_Wave 在 Ares 的范围与反转规则下记录单元格。WaveClass_Update（`100571A0`）之后不再更新激光：每帧它的 AmbientDamage 打击那些单元格，随后强度减 6，低于 32 时波消失，因此它一共在 22 帧上造成伤害。客户端填充它的六点多边形，按强度提亮红与蓝（Draw_Laser `0x7609E0`，在 Ares 中用武器的颜色调 ModifyWaveColor）。
- 空爆与分裂：BulletTypeExt 的 `Splits`、`RetargetSelf`、`RetargetAccuracy`、`AirburstSpread` 与 `AroundTarget`（`+0x1C`..`+0x30`）会被读取；`Airburst=` 或 `Splits=` 会走冲击梯的空爆分支。尾部向爆点 `AirburstSpread=` 范围内的每个地图单元格发送一个 `CreateBullet` 子体（伤害、弹头、速度、`Bright=`、`ProjectileRange=`）——默认 1.5 时就是周围的 9 格；原版唯一的 `Airburst=` 射弹 `[V3AirburstP]` 没有任何武器发射——或者在 `Splits=` 时向附近 Techno（CanAffectHouse、1280 leptons 以内、对飞机看 `AA=`）与随机单元格发送 `Cluster=` 个子体，并按 `RetargetAccuracy=` 重新指定目标。每个子体为自己的下落向量抽取一次 Scenario 的 `RandomRanged(0, 31)`（`launch::ares_airburst_launch_velocity`，即 YRpp `Math::sin` 所调用的游戏正弦表）。
- `StartInMultiplayer.Types`（CountryExt `+0x1C0`，基于 TechnoTypeClass::Find 的 NullableVector，在 `.WithConst` 之前读取，不被继承）：为阵营自己的国家列出一组类型时，它们按列表顺序成为起始单位候选，只限 Unit 与 Infantry 类型，且不过 AllowedToStartInMultiplayer、Owner、科技等级或 BaseUnit 过滤。只列其他类型时就是原版的双空拒绝（`0x5D72AB`）；解析后为空的列表返回成功（`0x5D743E`），于是该阵营什么都不生成，却记入全部预算。没有步兵候选时，阵营总会抽到车辆。未定价的预算按无符号算术求平均：非被动国家所列 Unit/Infantry 类型的集合，加上未列出的国家在游戏科技等级内拥有的 AllowedToStartInMultiplayer 类型，BaseUnit 排除在外。
- 飞机机库那一行去掉了 `UnitRepair=` 门槛：人类玩家的飞机停在其 `Dock=` 列出的建筑上时，只要该建筑有空的或自己的接触槽、没有第一位乘客（`+0x118`，TechnoClass 的 `Passengers.FirstPassenger`，按 `BuildingClass::Receive_Radio 0x43C2D0` 的类型）、且 CAN_LOAD 为 ROGER，就回答 Enter，否则 NoEnter；其他建筑仍回答 Select。现在鹞式战机点一下就能进入自己的空军指挥部。
- `HunterSeeker=` 的 Fly 在起飞时按 `HunterSeeker.EmergeSpeed` 爬升，其余时候按 `.AscentSpeed`，下降时按 `.DescentSpeed`（不是运输船时），各自受剩余距离限制，并在缺失时回落到 `[General]` 的值。它从不着陆：着陆回调在没有目标时获取一个目标，一旦成功就停止着陆，爬回该类型的飞行高度，取消第一个接触并攻击。
- 处于铁幕下的时空传送单位不再在自己的落点上压死自己。在水面格上，因缺电而离线的 Unit 不会漂浮，而 `SpeedType=Hover` 的 `JumpJet=` Unit 会在没有入场测试的情况下下沉（`0x718A66`）。

## 等效

| 钩子 | Ares.dll | 名称 | 原因 |
|---|---|---|---|
| `0x70CEA0` | `10054310` | TechnoClass_EvalThreatRating_Verses1 | 威胁评分读取 `WarheadType::interaction`，即 Ares 的 verses 表（`sim::combat::greatest_threat`） |
| `0x70CF45` | `100542E0` | TechnoClass_EvalThreatRating | 相同 |
| `0x76110B` | `10057180` | WaveClass_RecalculateAffectedCells_Clear | Ares 把计数清零而不是释放；对应 `Vec::clear`（`sim::wave`） |
| `0x483226` | `1005F970` | CellClass_CrateBeingCollected_Firepower2 | 随箱子倍率一起移植（`sim::crates::effects`）；把幅值存进 1.0 槽位就是原版的乘积 |
| `0x523932` | `10041890` | InfantryTypeClass_CTOR_Initialize | 把原版构造函数未设置的序列音效字段清零；Rust 的序列从零开始 |
| `0x72FA1A` | `1002FA50` | Sides_MixFileYuriFiles1 | `Sidebar.YuriFileNames` 在 `render::sidebar_chrome` 中选取 RADARY/BKGD*Y（`SidebarArtNames::for_yuri`，同级还有 `1002FA60`/`1002FA70`） |
| `0x6FFF9E` | `10056D70` | TechnoClass_GetActionOnObject_IvanBombsB | 跳过原版的自爆档位；`Simulation::bomb_detonate_action` 改为回答 Ares 的谓词 |
| `0x643BB9` | `1002F890` | ProgressScreenClass_UpdateSingleProgressBar | 战役进度条那一行不显示配色：DrawFill `0x643400` 通过 `+0x74` 的 SPLDBR 转换绘制，`+0x71` 在模式 0 下不画轮廓，标签为空（`app::loading::pump::render`） |
| `0x55403D` | `1002F850` | LoadProgressMgr_Draw_SkipShadowOnNullString3 | 加载文本的绘制只在已排版字形后面加底衬，每个构建都如此（`app::loading::pump::render`）；原版会在空的 `GUI:LoadingEx` 下混合一个方框 |

## 不适用

| 钩子 | Ares.dll | 名称 | 原因 |
|---|---|---|---|
| `0x5BE974` | `100079D0` | MouseClass_GetCursorFirstFrame | 表读取器只服务 `Tactical::DrawWaypointPaths`，而它的 YR 路径始终为空（`render::cursor_atlas`） |
| `0x5BE994` | `10007A50` | MouseClass_GetCursorFrameCount | 相同 |
| `0x4F8F54` | `1002F610` | HouseClass_Update_SlaveMinerCheck | 在 3.0 中不可达：HasBeenDefeated（`10024990`，钩子 `0x4F8EBD`）总是返回到 `0x4F8F87`，越过了它 |
| `0x474DEE` | `10067700` | INIClass_GetFoundation | 只记录无效值的调试日志 |
| `0x474E8E` | `10067740` | INIClass_GetMovementZone | 相同 |
| `0x477007` | `10067760` | INIClass_GetSpeedType | 相同 |

## 残留

| 钩子 | Ares.dll | 名称 | 原因 |
|---|---|---|---|
| `0x5227A3` | `1002F9C0` | Sides_Disguise | `InfantryClass::ClearDisguise`（`0x522780`）的 PermaDisguise 分支没有 Rust 调用者（伤害揭示只接纳非 PermaDisguise 类型）；同一函数的构造分支 `0x6F422F` 已移植 |
| `0x4016F0` | `1005AF20` | IDXContainer_LoadSample | Ares 的散装 WAV 采样与额外音频包（`Misc/Audio.cpp`）；客户端音频两者都没有 |

2026-11-08 后续一轮移植的机制说明：

- `.WithConst`：建造场是 `[AI] BuildConst=` 中该阵营预期能建造的第一座建筑；它会被建造，ForceMission(Guard)（Assign_Mission，vt+0x1F0），地基大于 2 时 BaseSpawnCell 向左上移动一格，电脑阵营会在其基地格上执行建造场部署的 AI 那一半——现在与 `deploy_mcv` 共用一个辅助函数（`Simulation::refresh_ai_base_after_deploy`，`0x00505180` 加节点零、BasePlan 中心与三个锁存）。随后原版放置把建造场放在该格，否则放在附近。BaseCenter 接着 QueueMission(Construction, 1)，并在放置范围内对阵营的每座 ConYard 执行 Enter_Idle_Mode(0, 1)，无论基地开关。追踪到的建起过程：建造场在它的 Unlimbo 期间打开，早于该 Unlimbo 自己的 Enter_Idle_Mode(1, 1) 排入 Construction。人类的建造场在其格子 Put 时打开：Mark（`0x0043F180`）到达 CellClass::AddContent，其 DiscoveredBy(PlayerPtr)（`0x0047E9DC`）在战役之外运行，而 Building 的 DiscoveredBy（`0x0044D5D0`）在强制 Guard 为当前任务、队列为空时接纳人类的建筑。电脑的则在所有者发现时打开（`0x00440E76`），当前任务就是强制 Guard。打开会置位就绪字节（`+0x6DD`）；BaseCenter 的 QueueMission 启动 Construction，第一次 Update 的 Mission_Construction 重新开始建起，而残留的就绪字节让该 Update 的第二次就绪检查（`0x0043FF91`）启动排队的 Guard，于是 Mission_Construction 的完成状态从不运行。早先的一次解读让人类的建造场保持关闭；它的测试是在战役发现规则下跑的。
- 地形火焰：`TerrainObjectState` 上的 IsOnFire（`+0xCC`），置位时保存并参与哈希。树拥有自己的火焰动画（`AnimObject::owner_terrain`，按绝对坐标保存，因为树从不移动）；SetOwnerObject 的最后一次分离回调是 Finish_Fire_Death，指针到期会分离它们，致命分支会清除它们的循环（ClearLoopsForOwner `0x00422B80`）。`Sparky=`（WarheadTypeClass+0x14A）、`TreeFire=` 与 `TreeFlammability=`（Rules+0x588，构造函数 0.1）会被读取。残留：Finish_Fire_Death 对零生命值树的崩塌不可达（致命一击会在同一次调用里 UnInit 那棵树）；传播在整段阶段步骤之后运行，而不是紧接 IsAnimated 绘制之后，只有一棵动画的、可燃的、非生成型树在该帧到达中点时才有区别；缺少 `TreeFire=` 条目时不会构建动画，而原生会不加检查地索引。
- 原版发现：当阵营两种起始单位候选都没有时，gamemd 的 `GenerateStartingUnits`（`0x5D70F0`）返回 false，其调用者 `Generate_Starting_Units`（`0x5D6D80`，`0x5D6F77` 之后的 vt+0xCC 调用）立即返回，于是后面的阵营既没有单位也没有资金；VERA 只跳过该阵营。

## 测试

`StartInMultiplayer.WithConst` 有 `ares_start_with_const_places_a_construction_yard_for_the_base_unit`（`sim::scenario_bootstrap`）；地形火焰有 `ares_a_sparky_hit_sets_a_flammable_tree_alight_until_its_fire_anim_ends` 与 `ares_a_burning_tree_spreads_to_its_flammable_neighbours`（`sim::terrain_fire`）；HunterSeeker 的步进有 `ares_hunter_seeker_detonates_and_descends_inside_its_proximities`（`sim::hunter_seeker`）。`StartInMultiplayer.Types` 有 `ares_start_in_multiplayer_types_replace_the_starting_candidates` 与 `ares_start_in_multiplayer_types_enter_the_unit_cost_average`（`sim::scenario_bootstrap`）；Dock 那一行有 `ares_a_harrier_enters_its_listed_dock_and_keeps_select_elsewhere`（`sim::world::passenger_entry_tests`，原版），它取代了原版中“服务站上空的喷气机回答 NoEnter”的检查；HunterSeeker 的飞行有 `ares_hunter_seeker_climbs_and_descends_at_its_speeds`（`sim::movement::fly_height`）与 `ares_hunter_seeker_skips_the_landing_callback`（`sim::world::fly_landing`）。

激光波有 `ares_laser_wave_damages_its_cells_on_each_update_until_it_fades`（`sim::world::world_tests`，原版）与 `laser_wave_constructor_extends_its_beam_and_takes_its_type_size`（`sim::wave`）。

Ares 的空爆有 `ares_airburst_sends_one_child_to_each_cell_within_the_spread` 与 `ares_splits_send_cluster_children_to_nearby_technos_or_random_cells`（`sim::combat::airburst`），取代了旧的“Ares 没有尾部”检查。Ares 替换了两处原版原生对照：band-11 的单元格扩散预言机与繁忙工厂改道行只在没有 Ares 时运行，激光诞生语料在 Ares 下跳过宽度与支援检查。Ares 的行为在旁边有自己的测试（`ares_area_damage_walks_the_cell_spread_enumerator_ring_order`、`ares_busy_factory_exit_takes_another_type_that_can_build_the_product`、`ares_laser_thickness_sets_the_fire_at_and_spawn_laser_widths`）。
