---
layout: default
title: "可选的Ares游戏错误修复"
lang: zh-CN
---

# 可选的Ares游戏错误修复 <a id="optional-ares-gameplay-bugfixes"></a>

[English](../ares-bugfixes.md) · **简体中文** · [Deutsch](../de/ares-bugfixes.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 3.0 更正了 `Misc/Bugfixes.cpp`、`Misc/Bugfixes.Safeguards.cpp`、`Misc/Bugfixes.Buffer.cpp` 和 `Misc/Bugfixes.Perf.cpp` 中的一组 gamemd 行为，以及 `Misc/Savegame.cpp` 中的 crate 修复；这些不需要 INI 键。当游戏玩Ares ([Ares](ares.md)) 时，每个版本都会进行这些更正；其他游戏保留原始行为，包括错误。每个 Rust 端口都位于被挂钩的 gamemd 函数的引擎所有者中，位于游戏的 Ares 开关 (`rules::ares_switch`) 后面，旁边引用了 Ares.dll 函数和 gamemd 挂钩。第 2 部分（表末尾的 Buffer 和 Perf 行）也有 `sim::ares_bugfixes_buffer_tests` 和 `sim::combat::ares_cliff_tests`。

缓冲区挂钩通过 ParseList（`1005B340` 及其实例）读取规则类型列表：0x800 缓冲区、逗号标记和 **Find，而不是 FindOrAllocate**，因此不会删除注册表保存的列表名称，并且不会为其分配类型。 Retail 注册其列表名称，但 WCLBOLT2 除外（因此天气控制器显示两个螺栓），并且系统仅注册 DamageParticleSystems 名称 (SmallGreySmokeSys)。依赖分配的装置现在注册它们的名称，并且原始分配顺序的预言机测试在没有 Ares 的情况下运行。

重点测试：`sim::ares_bugfixes_tests`，加上所有者测试中的Ares案例：`techno_ai`（空中目标）、`capture_manager_tests`（建筑命运）、`unit_repair_seek_tests`（维修站）、`failed_yard_repack_tests`（强制MCV放置）、`transport_unload`（炮手）、`temporal_tests`（顶层）、`tesla_charging_tests`（单位充电器）、`lifecycle_tests`（波浪墙）、`burst`（保留索引）。其行编码固定错误的库存预言机测试采用 Ares 期望或在 Ares 播放时跳过这些行：突发索引预言机、`deploy_tests`（卸载返回）、`recruit_oracle_tests`（平方距离溢出的行）、`genetic_converter_tests`（拒绝 MakeInfantry 行）和客户端的 `pending_production_tests`。

状态：**已移植**； **演示**（绘图、声音、UI 文本：除非另有说明，否则不会移植）； **不适用**（VERA 无法达到的状态的碰撞防护，或 DLL/CRT/内存/日志记录/保存管道）； **等效**（VERA 已经在每场游戏中表现得像Ares）； **剩余**（游戏性，但其主机未移植）； **超级武器**（交给超级武器链）。

| gamemd 钩子 | Ares.dll |Ares有何变化？状态 |
| --- | --- | --- | --- |
| `0x413FA3` | `1005C2D0` |飞机的`Cloakable=`类型奠定了其隐身能力|移植：`cloak_disguise::type_seeds_stealth`；库存不再种子飞机/建筑物|
| `0x414D36` | `1005C190` |一架飞机保留一个空中目标（AircraftClass::AI 每帧都会丢弃它）|移植：`techno_ai`飞机访问|
| `0x418478`、`0x4186D7`、`0x418826`、`0x418935`、`0x418A44`、`0x418B40` | `1005C2F0`..`1005C390` |当射击杀死目标时，Mission_Attack 会跳过目标单元分散（以及目标调用）|等效：`aircraft_release` 分散和目标跳过丢失的目标（本机取消引用它）|
| `0x41D887` | `1005C3B0` |空袭`SovParaDropInf=` 列表 |不适用：防撞保护（读取空列表的第 0 项）|
| `0x4239F0` | `1005C410` |带有`DamageRadius<0`、没有弹头或伤害 0 的弹跳动画不会造成任何损害 |移植：`anim_class::anim_bounce_contact` |
| `0x424B23` | `1005C3E0` |无法放置步兵的 MakeInfantry 动画会结束并 UnInits | |移植：`anim_class::anim_make_infantry` |
| `0x441C21`、`0x7387D1` | `1005C4D0`、`1005D530` | `ShakeScreen=0` 不再除以零 | n/a：屏幕抖动是演示； VERA 不分任何东西 |
| `0x441D25` | `1005C4C0` | DestroyAnims 重映射 |较早移植 (`destruction_effects`) |
| `0x442CE0` | `1005C4F0` |建筑物的类型`Cloakable=` 播种其隐身能力 |移植`0x413FA3` |
| `0x4430E8` | `1005C470` |删除名称为空的日志行 |不适用：记录 |
| `0x449FF8` | `1005C5D0` |重新包装的 MCV 被放置并带有 `IKnowWhatImDoing` 凸起；失败不予退款|移植：`world_spawn::finish_undeploy`；残差：转换尾部未在尚未放置的单元上运行 |
| `0x44A5F0` | `1005C550` |销售幸存者：在工程师之后最多有九次重新选择，然后没有（原始循环）|移植：`crew_survival::spawn_sale_crew` |
| `0x44A8A2` | `1005C530` |一座已售出的建筑记得它的幸存者已经出局（NoSurvivor）|移植：`production_sell::sell_stage_one` |
| `0x455E4C` | `1005CB50` | FindRepairBay 只询问单位海军类型的没有飞机停机坪的舱位，并且只需要 ROGER | ROGER | ROGER | ROGER | ROGER | ROGER移植：`unit_repair_seek` |
| `0x4586D6` | `1005C510` | KillOccupants 将杀手注册为占领者的驱逐舰（香草交换了它）|移植：`passenger::garrison_eject::kill_building_occupants`将每个乘员登记为被袭击者杀死（[dormant-stock-rules.md](dormant-stock-rules.md#assaulters)）|
| `0x4692A2` | `1005C630` |第二次入室攻击事件重读标签 |等效：标签调度程序重新读取标签 (`capture_manager`) |
| `0x4693B0` | `1005C650` |一个单位的电力突击射击也可以冲向一座不可战胜的建筑 |移植：`tesla_charging::electric_assault_detonation` |
| `0x469467` | `1005C600` |时间也使空中或顶层发生扭曲 |移植：`temporal::temporal_detonation` |
| `0x472198` | `1005C6C0` |与悬而未决的寄生虫没有精神控制联系介绍|
| `0x47243F` | `1005C680` |被攻陷的电脑大楼排队守卫，无缘滚滚|移植：`capture_manager::decide_unit_fate` |
| `0x4748A0` | `1005CC40` | ReadPip 没有默认索引失真；整数值 |移植：`IniSection::read_pip` (`rules/ini_value.rs`)；负整数保留当前帧 |
| `0x4759D4` | `1005CD00` | WriteEdge 具有超出范围的边缘 |不适用：INI 编写器 |
| `0x47F9A4` | `1005C6F0` |墙壁以主人的颜色绘制 |介绍|
| `0x483BF1`、`0x565215` | `1006ADE0`、`1006AEC0` |加载的保存保留其箱子：CellClass::Load 不再清除 CRATE 或 WCRATE 覆盖 (179, 242) 并且 Map 的 no-init 构造函数不再清空箱子槽 (#895374, `Misc/Savegame.cpp`) |移植：`Simulation::restore_map_authority_after_user_load` 跳过`reset_crates_after_user_load` |
| `0x48A4F9` | `1005D070` |负伤害包根据强度选择爆炸 |移植：`detonation_anim::select_with_context` |
| `0x4B5EB0`、`0x4B5F9E`、`0x4B619F` | `1005C8B0`、`1005C890`、`1005C870` |在没有武器的情况下掉落吊舱拖车烟雾，报告除以零，未设置时没有 AtmosphereEntry 动画 |超级武器：DropPod 机车 (`0x004B5B70`, `0x004B6040`) 还没有端口 |
| `0x4C6DDB` | `1005CE40` | ARCHIVE 活动不会提供没有存档的销售物品 |移植：`world_commands::execute_archive_event` |
| `0x4CA0E3` | `1005C960` |废弃的建筑生产清除了侧边栏指向它的指针 | n/a: 悬空指针守卫； VERA 的放置不包含对象指针 |
| `0x4CA437` | `1005C9A0` | FactoryClass::ComputeCRC 跳过崩溃日志 |不适用：记录 |
| `0x4D5782` | `1005C9F0` | Approach_Target 不会追逐被动获取的目标 |移植：`foot_approach::approach_foot_target` |
| `0x4D9EE1` | `1005CA30` |仓库码头坐标出售一个单位 |移植：`production::foot_can_be_sold` ([ares-reverse-engineering.md](ares-reverse-engineering.md)) |
| `0x4DB87E` | `1005CA50` |脚上的寄生虫找到了新的位置移植：`ground_pose::foot_set_location` |
| `0x4FA2E0` | `1005CC10` | SetThreat 拒绝负索引 |移植：当 Ares 播放时，`house_threat::HouseSpatialThreat::adjust` 会跳过其网格之外的内核，重建的内联内核也是如此，它本身会越过网格写入 |
| `0x5005CC`、`0x50067C`、`0x5007BE` | `1005CBD0`、`1005CB30`、`1005CBF0` |步兵生产请求旗帜不再归属于车辆旗帜 |移植（演示）：`app::sidebar_projection` 客串预测 |
| `0x50928C` | `1005CC30` |空工厂未删除（破坏的析构函数）|不适用：Ares泄露工厂； VERA 不断删除它（没有明显差异）|
| `0x51DF27` | `1005CD50` |传送器的 Limbo 清除其传送机的标记坐标 |移植：`lifecycle::techno_limbo_with_context` |
| `0x51F716` | `1005CD20` |部署人员的卸载在守卫之后返回 1，而不是 450 |移植：`deploy::infantry_mission_unload` |
| `0x52070F` | `1005CDD0` |一名斗篷步兵浮出水面，仅在射程内开火 |移植：`world_fire` 步兵案例 9（无测试：火路装置）|
| `0x52BA78` | `1005D7F0` |动画 ParaDrop、Chronosphere、IronCurtain、Detonate、BlueMove 和 IvanBomb 光标 |演示文稿（光标计时）|
| `0x52BB64`、`0x53029E`、`0x6BD7E3` | `1005C940`、`1005CE30`、`1005C950` |基础 MIX 文件安装在 LANGMD.MIX 之前，`ares.mix` 安装在扩展存档之后，位于母版之前 |移植：`AssetManager::mount_base_mix_files` |
| `0x6BE9BD` | `1005D840` |Ares资源|不适用：DLL/资源管道 |
| `0x531726`、`0x53173F` | `1005D130`、`1005D140` |加载屏幕点 |介绍|
| `0x534F89`、`0x5C9A6E`、`0x5FDDA4`、`0x615BD3`、`0x6BB9DD`、`0x720A61`、`0x720C42`、`0x720DE8`、`0x720F37` |各种|日志行 |不适用：记录 |
| `0x547043` | `1005E270` |缺少tileset文件的致命错误|不适用：装载机诊断 |
| `0x56017A`、`0x5601E3` | `1005CF10`、`1005CF00` |选项对话框分辨率限制 |演示文稿（启动器 UI）|
| `0x56BC54` | `1005D4A0` |具有 512 边界检查的威胁索引 `(130*Y)/4 + X/4 + 131` |移植：`house_threat::HouseSpatialThreat::caller_index`，仅适用于`0x0056BC50`呼叫者（单元`0x00481884`，脚部`0x004D8657`/`0x004D8664`，房屋重建`0x005094BE`/`0x0050957C`）；内联读取器（`0x0056BCD0`、`0x00585F40`、层次结构种子）保留股票索引，因此每隔四行就有一个威胁远离它们读取的单元格。仅影响计算机威胁地图 |
| `0x5CB0B1` | `1005D020` |性能定时器为零|不适用：CRT |
| `0x5F6515`、`0x5F6560` | `1005C1A0`、`1005C240` | 64 位 XY 距离平方，固定为 `INT_MAX` |移植：`util::native_coord::squared_xy_distance`（团队招募/中心，码头搜索）|
| `0x5F698F` | `1005CE70` | GetCell 跳过重复查找 |不适用：没有行为改变 |
| `0x5F77F0` | `1005CE80` |通过 `delete` 释放 Pip SHP |不适用：内存|
| `0x621B80` | `1005C720` | FillRect 裁剪到表面 |介绍|
| `0x62A2F8` | `1005CF20` |受害者死亡两级的寄生虫会以炸弹形式从受害者身上掉落 |移植：`parasite::parasite_pointer_expired`（无测试：寄生装置）|
| `0x62C2ED`、`0x62CDE8` | `1005CFE0`、`1005CFA0` |气体和火粒子将其 Techno 所有者及其房屋命名为攻击者 |移植：`particles::gas`、`particles::fire`（无测试：仅归因）|
| `0x65D8FB`、`0x65EC4A` | `1005D170` |援军（行动 7、80、107）需要一栋现有房屋，而不是多人游戏中被击败的`Player@X` 房屋 |移植：`team_script_vm::reinforcements`（无测试）|
| `0x671152` | `1005D040` | PrismSupportModifier | 棱镜支持修改器较早移植 (`ruleset`) |
| `0x69281E` | `1005C790` |电源切换光标操作 |移植：`app::input::power_mode::admits` ([ares-commands.md](ares-commands.md)) |
| `0x699C1C` | `1005CA80` |清除文件之间的 PKT INI |不适用：装载机管道|
| `0x6B7D50` | `1005D0A0` | CountDockedSpawns 使用已完成的停止计时器对死节点进行计数 |演示：只有点数、NoSpawnAlt 和数字显示屏读取它 |
| `0x6E20D8` | `1005D150` | DestroyAttached 传递存活下来的接收器而不是循环 |移植：`trigger_runtime` 操作 32（由`destroy_attached_*` 测试覆盖）|
| `0x6F661D` | `1005D280` |一座死建筑的最后一个生命值呈红色 |介绍|
| `0x6F7561` | `1005C450` | InRange 的飞机发射器平面臂（经过普通测试的 AircraftType）|移植：`in_range::direct_reaches` |
| `0x6FA2C7` | `1005D330` |敞篷交通工具的乘客不会被动画所吸引 |介绍|
| `0x6FC339` | `1005D200` |炮手 OpenToppped 运输机的 Temporal 射击需要自己的 TemporalImUsing |移植：`fire_error` T22（无测试：需要火灾查询装置）|
| `0x6FCA30` | `1005D2B0` | DecloakToFire：隐形交通工具的乘客回答“隐形”|移植：`fire_error` T48（未测试）|
| `0x6FCF53` | `1005D320` | Assign_Target(NULL) 保留 CurrentBurstIndex |移植：`concrete_effects::represented_assign_target_admitted` |
| `0x700E47` | `1005D1C0` |坠落或扭曲的单位无法部署 |移植：`deploy::can_deploy_slash_unload` |
| `0x707A47` | `1005D2E0` | LastTarget 到期后清除 |不适用：VERA 不保留 LastTarget |
| `0x707B09` | `1005D300` | MindControlledBy 在控制器到期时被清除 | n/a: 悬空指针守卫；捕获管理器的释放清除了 VERA 的 id 链接 |
| `0x70CBDA` | `1005D260` |轨道炮线损坏命名消防员的房子移植：`railgun`（无测试：接收器已经从现场发射器中派生出它）|
| `0x7119D5`、`0x716D98`、`0x717823`、`0x717855` | `1005D350`、`1005D390`、`1005D3C0` |无初始化构造函数和调色板指针重置 |不适用：保存/加载管道 |
| `0x715857` | `1005D380` |调色板限制|较早移植 (`ruleset`) |
| `0x71810D` | `1005D3E0` |停用或关闭的传送器拒绝 Move_To |移植：`teleport_movement::teleport_move_to` |
| `0x718871` | `1005D420` |两栖或 WaterBeach MovementZone 在时空扭曲后漂浮 |移植：`teleport_chrono::chrono_post_warp_validation`（无测试：chrono 夹具）|
| `0x71AA52` | `1005D470` | IsAlive 在变形对象的 UnInit 之前被清除 |不适用：驻军指针防撞装置 |
| `0x71AF2B` | `1005D460` |不可扭曲的时间目标|较早移植 (`temporal`) |
| `0x72920C` | `1005D500` |没有目的地的隧道车停靠|移植：`tunnel_process::tunnel_pre_dig_in` |
| `0x730DB0` | `1005CAF0` | Guard 键仅命令玩家自己的可控对象 |移植：`world_commands::area_guard_key_command`（无测试）|
| `0x730EE5` | `1005D110` | Stop 键可跳过狂暴的物体 |移植：`app::input::dispatch::stop_qualifies`（无测试）|
| `0x737CE4` | `1005D5E0` |海军造船厂中的一艘船受到损坏 |移植：`world_receiver` 通过`production_spawn::unit_war_factory_contact`（无测试）|
| `0x73D81E` | `1005D5B0` | `Gunner=` 运输机保留了最后一位乘客（不是带有炮塔的运输机）|移植：`transport_unload` |
| `0x73F7DD` | `1005D550` |只有盟军建筑的围脖才可以通过 |移植：`object_entry` |
| `0x7440BD` | `1005D610` |一个被移除的单位离开了它的坦克掩体 |移植：`lifecycle::techno_limbo_with_context`（无测试）|
| `0x749088` | `1005C9C0` | UnitTracker 计数器固定为 512 | n/a: 得分计数器的溢出保护 VERA 不使用 |
| `0x74A884` | `1005D640` |体素动画反弹：每个​​对象拥有自己的伤害副本，接下来先阅读，跳过 |移植：`voxel_anim_effects` |
| `0x75F46E` | `1005D7A0` |波浪只能用`Wall=yes`弹头摧毁墙壁|移植：`Simulation::commit_logic_wave_damage_request` |
| `0x7BB445` | `1005D7D0` |在失败的锁上绘制椭圆 |不适用：表面管道|
| `0x7272B5` | `1005E2B0` |触发命名未知房屋的触发器不会得到任何结果等效：`map::triggers` 将负索引解析为 no house |
| `0x41088D` | `1005E230` |超过 24 个字符的类型 ID 的消息 |不适用：诊断 |
| `0x42461D`、`0x42463A`、`0x48A507`、`0x6CF3CF`、`0x7077EE`、`0x71A922` | — | 3.0 DLL 中缺少 Ares 0.A 挂钩 |不适用：Ares 3.0 中没有 |
| `0x44A03C`、`0x739956`、`0x519FF8` | — | 0.A hooks 在 3.0 中移出 Bugfixes.cpp |此处不适用：现在在`Ext/Techno/Hooks.cpp` 和`Ext/Infantry/Hooks.Saboteur.cpp` |
| `0x66D55E` | `1005BB00` | Buf_General：`[General]` paradrop、AnimToInfantry、Secret*、HarvesterUnit、BaseUnit、PadAircraft、Shipyard、RepairBay、WeatherCon* 和 BridgeExplosions 列表首先通过 ParseList 读取：0x800 缓冲区，仅查找（未知名称被删除，未分配）； `*ParaDropNum=` 到 ParseList<int> (`1005B030`)，这会删除不转换的令牌 |移植：`native_processing::allocate_general_references`、`ParadropList::read_counts`； DefaultMirageDisguises 的原读仍沿用并取代它 |
| `0x67062F`、`0x66FA13`、`0x66F7C0`、`0x66F589`、`0x66F34B`、`0x66DD13`、`0x66DB93` | `1005BA30`、`1005BDF0`、`1005BDB0`、`1005BE00`、`1005BDD0`、`1005BE10`、`1005BA40` |跳过这些列表的原始 0x80 FindOrAllocate 读取（Buf_PPA 恢复 PrecessionProcAlternate、Buf_RepairBay NoParachuteMaxFallRate）|移植`0x66D55E` |
| `0x66BC71` | `1005BA50` | Buf_CombatDamage：Scorches..Scorches4 和 SplashList 通过 ParseList |移植：`native_processing` CombatDamage（仅查找 Scorches 读取不分配任何内容；VERA 没有 Scorches 消费者）|
| `0x672B0E` | `1005B830` | Buf_AI：通过 ParseList 的二十个 `[AI]` 构建列表，通过 ParseList<int> 的 AIForcePredictionFudge |移植：`allocate_ai_references`、`GeneralRules::ai_force_prediction_fudge` |
| `0x7125DF`、`0x713171`、`0x713C10` | `1005BF90`、`1005C020`、`1005C040` | TechnoType DamageParticleSystems、DestroyParticleSystems、Dock、DebrisMaximums、DebrisTypes、DebrisAnims 通过 `0x7125DF` 处的 ParseList 进行；稍后的 Dock 和粒子系统读取被跳过 |移植：`process_techno_base`、`ObjectType::debris_maximums` |
| `0x75D660`、`0x75DAE6` | `1005C080`、`1005C0E0` | WarheadType AnimList、DebrisMaximums、DebrisTypes 通过 ParseList at `0x75D660`；稍后的碎片读取被跳过|移植：`process_warhead_family`、`WarheadType::debris_maximums` |
| `0x772462` | `1005C0F0` | WeaponType `Anim=` 通过 ParseList |移植：`process_weapon_family` |
| `0x511D16` | `1005BE70` |乡村老兵通过ParseList列出|较早移植 (`process_house_family`) |
| `0x4750EC`、`0x475107` | `1005BED0`、`1005BEF0` | ReadHouseTypesList (Owner、RequiredHouses、ForbiddenHouses、SecretHouses) 读入 0x800 缓冲区 |移植：`object_type`房屋列表；剩余：Phobos `SuperWeaponSidebar.*Houses`（同一读者）在游戏玩 Ares 时将 0x80 保留在 `phobos` 版本中 |
| `0x47527C`、`0x475297` | `1005BED0`、`1005BEF0` | GetAlliesBitfield 缓冲区 |较早移植 (`read_houses_list`) |
| `0x7274AF`、`0x7274C8`、`0x727529`、`0x727544` | `1005BED0`、`1005BEF0`、`1005C070` |触发 `[Events]`/`[Actions]` 行读入 0x800 缓冲区 |不适用：INI 加载程序 (`0x00525A60`) 保留一行的 511 字节，因此值永远不会填充原始 512 字节缓冲区 |
| `0x6A9348` | `1005BF00` |浮雕工具提示格式为 `_TRUNCATE` |不适用：缓冲区保护； VERA 将工具提示构建为字符串 |
| `0x70CAD8` | `1005BF80` |与地面接触的轨道炮线不再在那里滚动可破坏的悬崖塌陷|移植：`railgun::line_damage` |
| `0x489562` | `1005BE20` | DamageArea 在空中接收器之后和展开行走之前滚动冲击单元的可破坏悬崖 (RandomRanged(0,99) < CollapseChance) |移植：`world_receiver::collect_area` |
| `0x48A634`、`0x5FF86E`、`0x422FCC`、`0x550BCA`、`0x62CEC9`、`0x6D7847`、`0x420F40` | `1005E090`、`1005E190`、`1005E020`、`1005E0B0`、`1005E170`、`1005E1B0`、`1005E000` |当帧速率满足游戏速度目标时，细节效果（弹头闪光、聚光灯、动画、激光、粒子、像素闪光、Alpha 形状）保持不变（`RulesExt::DetailsCurrentlyEnabled` `1002A6C0`：`fps >= 60/clamp(GameSpeed,1,6)` 在要求规则滞后之前）|演示：未移植； `app::presentation::detail::DetailState` 没有游戏速度输入 |
| `0x551A30` | `1005E0D0` |地面层的单个相邻 Y 排序通道成为每帧层的十五分之一的完整`std::sort`（`CurrentFrame % 15`，四分之一块重叠，最后一个窗口到末尾）|不适用：VERA 的模拟使地面保持无序，并且其图片每帧对整个层进行排序 (`Simulation::ground_draw_order`)，此修复方法接近 |
| `0x5F6612` | `1005E140` | UnInit 仅在 Limbo 失败时才宣布对象过期； Limbo 自己的 Destroy(1) 广播是唯一成功的 |残余：VERA 保持广播及其围绕 Limbo 的步骤的顺序；差异仅表明听众以不同的方式对待重复或较早的广播（死建筑动画槽）；独立的生命周期机制|
| `0x725A1F` | `1005E040` | `[General] Behind=` 动画的到期不会向动画侦听器宣布 |不适用：只有其所有者持有背后动画，并且所有者在销毁它之前将其丢弃（`techno_ai` 背后指示器）|
| `0x6F90F8`、`0x707EEA`、`0x70133E`、`0x458E1E` | `1005E210`、`1005E1D0`、`1005E1F0`、`1005E070` | `max`/`min` 宏不再调用 GetWeaponRange / GetFoundationWidth 两次 |不适用：相同的结果（`70133E` 的第二次乘客扫描重新计算相同的最小值）|
