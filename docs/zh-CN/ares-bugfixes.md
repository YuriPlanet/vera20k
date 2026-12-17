---
layout: default
title: "可选的 Ares 玩法缺陷修复"
lang: zh-CN
---

# 可选的 Ares 玩法缺陷修复

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Ares 3.0 在 `Misc/Bugfixes.cpp`、`Misc/Bugfixes.Safeguards.cpp`、`Misc/Bugfixes.Buffer.cpp` 与 `Misc/Bugfixes.Perf.cpp` 中纠正了一批 gamemd 行为，另加 `Misc/Savegame.cpp` 里的补给箱修复；这些都不需要 INI 键。游戏按 Ares 规则运行时（[Ares](ares.md)），每个构建都会做这些修正；其他游戏保留原版行为，缺陷也一并保留。每个 Rust 移植都落在被钩住的 gamemd 函数所属的引擎所有者里，处于游戏的 Ares 开关（`rules::ares_switch`）之后，并在旁边注明 Ares.dll 函数与 gamemd 钩子。第 2 部分（表格末尾的 Buffer 与 Perf 行）另有 `sim::ares_bugfixes_buffer_tests` 与 `sim::combat::ares_cliff_tests`。

Buffer 钩子通过 ParseList（`1005B340` 及其实例化）读取规则里的类型列表：0x800 缓冲区、逗号分隔的标记，以及 **Find 而非 FindOrAllocate**，所以注册表里没有的列表名会被丢弃，也不会为它分配类型。原版除 WCLBOLT2 之外都注册了自己的列表名（因此天气控制器显示两道闪电），而那些只有 DamageParticleSystems 才会点名的系统（SmallGreySmokeSys）则没有注册。过去依赖分配行为的夹具现在自行注册名称，验证原始分配顺序的基准测试则在无 Ares 时运行。

武器的 `Anim=` 列表是这条规则唯一的例外：原版 gamemd 的 `WeaponTypeClass::ReadINI` 会为它读到的每个名字分配类型，移植在两种模式下都为该列表保留这一解析方式，因此 Ares 模式只保留钩子更宽的 0x800 ParseList 缓冲区，而不保留其仅查找丢弃（#5711）。没有被 `[Animations]` 遍注册的名字也会加入 Animation 族，并在下一个 Process 遍读取其 ART 数据。弹头的 `AnimList=` 仍沿用 Ares 的仅查找读取，但它在武器族之后运行，因此现在也能找到武器族刚分配的名字（`[Controller]` 的 `YURICNTL`）。

重点测试：`sim::ares_bugfixes_tests`，以及各所有者测试里的 Ares 用例：`techno_ai`（空中目标）、`capture_manager_tests`（建筑命运）、`unit_repair_seek_tests`（维修位）、`failed_yard_repack_tests`（强制 Put MCV）、`transport_unload`（炮手）、`temporal_tests`（Top 层）、`tesla_charging_tests`（Unit 充电器）、`lifecycle_tests`（波浪墙）、`burst`（保留的索引）。有些原版基准测试的行固化了缺陷，Ares 生效时它们改用 Ares 的预期，或跳过这些行：突发索引基准、`deploy_tests`（Unload 返回值）、`recruit_oracle_tests`（平方距离溢出的行）、`genetic_converter_tests`（MakeInfantry 被拒绝的行）以及客户端的 `pending_production_tests`。

状态含义：**已移植**；**表现层**（绘制、音效、界面文字：除注明外未移植）；**不适用**（VERA 无法到达的状态下的崩溃防护，或 DLL/CRT/内存/日志/存档管线）；**等价**（VERA 在任何游戏中都与 Ares 一致）；**残留**（属玩法，但其宿主尚未移植）；**超级武器**（交给超级武器链）。

| gamemd 钩子 | Ares.dll | Ares 改了什么 | 状态 |
| --- | --- | --- | --- |
| `0x413FA3` | `1005C2D0` | 飞机的类型 `Cloakable=` 会种下它的隐形能力 | 已移植：`cloak_disguise::type_seeds_stealth`；原版不再为飞机/建筑播种 |
| `0x414D36` | `1005C190` | 飞机会保住在空中的目标（AircraftClass::AI 原本每帧丢弃） | 已移植：`techno_ai` 的飞机访问 |
| `0x418478`, `0x4186D7`, `0x418826`, `0x418935`, `0x418A44`, `0x418B40` | `1005C2F0`..`1005C390` | 一发打死目标时，Mission_Attack 跳过目标格子的散开（以及目的地调用） | 等价：`aircraft_release` 的散开与目的地跳过缺失的目标（原生会解引用它） |
| `0x41D887` | `1005C3B0` | `SovParaDropInf=` 列表为空时的空袭 | 不适用：崩溃防护（读取空列表的第 0 项） |
| `0x4239F0` | `1005C410` | `DamageRadius<0`、无弹头或伤害为 0 的弹跳动画不造成任何伤害 | 已移植：`anim_class::anim_bounce_contact` |
| `0x424B23` | `1005C3E0` | 步兵放不下的 MakeInfantry 动画会结束，并对其 UnInit | 已移植：`anim_class::anim_make_infantry` |
| `0x441C21`, `0x7387D1` | `1005C4D0`, `1005D530` | `ShakeScreen=0` 不再除以零 | 不适用：屏幕震动属表现层；VERA 本就不做除法 |
| `0x441D25` | `1005C4C0` | DestroyAnims 重映射 | 先前已移植（`destruction_effects`） |
| `0x442CE0` | `1005C4F0` | 建筑的类型 `Cloakable=` 会种下它的隐形能力 | 随 `0x413FA3` 一并移植 |
| `0x4430E8` | `1005C470` | 名称为空时的拆除日志行 | 不适用：日志 |
| `0x449FF8` | `1005C5D0` | 重新打包的 MCV 以 `IKnowWhatImDoing` 置位来 Put；失败不退款 | 已移植：`world_spawn::finish_undeploy`；残留：尚未放置的单位不会走转换尾部 |
| `0x44A5F0` | `1005C550` | 出售幸存者：工程师之后最多重选九次，然后不再有（原版会继续循环） | 已移植：`crew_survival::spawn_sale_crew` |
| `0x44A8A2` | `1005C530` | 被出售的建筑会记住幸存者已经出完（NoSurvivor） | 已移植：`production_sell::sell_stage_one` |
| `0x455E4C` | `1005CB50` | FindRepairBay 只询问与该单位海军类型一致、且不是飞机停机坪的维修位，并且只接受 ROGER | 已移植：`unit_repair_seek` |
| `0x4586D6` | `1005C510` | KillOccupants 把凶手登记为乘员的摧毁者（原版弄反了） | 已移植：`passenger::garrison_eject::kill_building_occupants` 把每个乘员记为由袭击者击杀（[dormant-stock-rules.md](dormant-stock-rules.md#assaulters)） |
| `0x4692A2` | `1005C630` | 第二次“被某阵营攻击”事件会重读 Tag | 等价：标签调度器会重读 Tag（`capture_manager`） |
| `0x4693B0` | `1005C650` | Unit 的 ElectricAssault 射击也会给可过载建筑充能 | 已移植：`tesla_charging::electric_assault_detonation` |
| `0x469467` | `1005C600` | Temporal 也会扭曲处于 Air 或 Top 层的 Foot | 已移植：`temporal::temporal_detonation` |
| `0x472198` | `1005C6C0` | 不对 Limbo 中的寄生体建立心灵控制链接 | 表现层 |
| `0x47243F` | `1005C680` | 被占领的电脑建筑排队 Guard，不做命运抽取 | 已移植：`capture_manager::decide_unit_fate` |
| `0x4748A0` | `1005CC40` | ReadPip 不再受“默认值当索引”的失真影响；按整数取值 | 已移植：`IniSection::read_pip`（`rules/ini_value.rs`）；负整数保留当前帧 |
| `0x4759D4` | `1005CD00` | 越界边的 WriteEdge | 不适用：INI 写入器 |
| `0x47F9A4` | `1005C6F0` | 墙壁按所有者颜色绘制 | 已移植（表现层）：`app::presentation::instances::overlays` 与 `render::overlay_atlas` 的墙体阵营色重映射 |
| `0x483BF1`, `0x565215` | `1006ADE0`, `1006AEC0` | 加载的存档保留补给箱：`CellClass::Load` 不再清除 CRATE 或 WCRATE 覆盖物（179、242），Map 的无初始化构造函数也不再清空箱子槽位（#895374，`Misc/Savegame.cpp`） | 等价：每局都保留存档里的补给箱（VERA 不设开关修复的存档错误；`Simulation::restore_map_authority_after_user_load`、`crates::runtime` 测试） |
| `0x48A4F9` | `1005D070` | 负伤害包按绝对值选择爆炸 | 已移植：`detonation_anim::select_with_context` |
| `0x4B5EB0`, `0x4B5F9E`, `0x4B619F` | `1005C8B0`, `1005C890`, `1005C870` | 空投舱拖尾无武器时的烟雾、报告除零、未设置时没有 AtmosphereEntry 动画 | 超级武器：DropPod 移动器（`0x004B5B70`、`0x004B6040`）尚无移植 |
| `0x4C6DDB` | `1005CE40` | ARCHIVE 事件不会把物品交给没有存档的出售对象 | 已移植：`world_commands::execute_archive_event` |
| `0x4CA0E3` | `1005C960` | 放弃在建建筑会清掉侧边栏指向它的指针 | 不适用：悬空指针防护；VERA 的放置不持有对象指针 |
| `0x4CA437` | `1005C9A0` | FactoryClass::ComputeCRC 跳过会崩溃的日志 | 不适用：日志 |
| `0x4D5782` | `1005C9F0` | Approach_Target 不追被动获得的目标 | 已移植：`foot_approach::approach_foot_target` |
| `0x4D9EE1` | `1005CA30` | 单位按仓库的停靠坐标出售 | 已移植：`production::foot_can_be_sold`（[ares-reverse-engineering.md](ares-reverse-engineering.md)） |
| `0x4DB87E` | `1005CA50` | Foot 的寄生体会取到新的 Location | 已移植：`ground_pose::foot_set_location` |
| `0x4FA2E0` | `1005CC10` | SetThreat 拒绝负索引 | 等价：每局都在 `house_threat::HouseSpatialThreat::adjust` 里跳过网格外的核，重建时的内联核同样处理；原生两者都会写出网格之外（VERA 不设开关保留的崩溃防护；`house_threat` 测试） |
| `0x5005CC`, `0x50067C`, `0x5007BE` | `1005CBD0`, `1005CB30`, `1005CBF0` | 步兵生产请求标志不再落到载具标志上 | 已移植（表现层）：`app::sidebar_projection` 的建造图标预测 |
| `0x50928C` | `1005CC30` | 空的 Factory 不会被删除（析构函数有缺陷） | 不适用：Ares 会泄漏该 Factory；VERA 继续删除它（无可察觉差异） |
| `0x51DF27` | `1005CD50` | 传送者的 Limbo 会清掉其 Teleport 移动器的 Marked 坐标 | 已移植：`lifecycle::techno_limbo_with_context` |
| `0x51F716` | `1005CD20` | 已展开步兵的 Unload 在 Guard 之后返回 1 而非 450 | 已移植：`deploy::infantry_mission_unload` |
| `0x52070F` | `1005CDD0` | 隐形步兵只在射程内才现身开火 | 已移植：`world_fire` 步兵 case 9（无测试：火线夹具） |
| `0x52BA78` | `1005D7F0` | 动画化的 ParaDrop、Chronosphere、IronCurtain、Detonate、BlueMove 与 IvanBomb 光标 | 表现层（光标时序） |
| `0x52BB64`, `0x53029E`, `0x6BD7E3` | `1005C940`, `1005CE30`, `1005C950` | 基础 MIX 文件在 LANGMD.MIX 之前挂载，`ares.mix` 在扩展档案之后、主 MIX 之前挂载 | 已移植：`AssetManager::mount_base_mix_files` |
| `0x6BE9BD` | `1005D840` | Ares 的资源 | 不适用：DLL/资源管线 |
| `0x531726`, `0x53173F` | `1005D130`, `1005D140` | 加载画面的格 | 表现层 |
| `0x534F89`, `0x5C9A6E`, `0x5FDDA4`, `0x615BD3`, `0x6BB9DD`, `0x720A61`, `0x720C42`, `0x720DE8`, `0x720F37` | various | 日志行 | 不适用：日志 |
| `0x547043` | `1005E270` | 缺少地形图集文件时的致命错误 | 不适用：加载器诊断 |
| `0x56017A`, `0x5601E3` | `1005CF10`, `1005CF00` | 选项对话框的分辨率下限/上限 | 表现层（启动器界面） |
| `0x56BC54` | `1005D4A0` | 威胁索引 `(130*Y)/4 + X/4 + 131` 与 512 边界检查 | 已移植：`house_threat::HouseSpatialThreat::caller_index`，仅对 `0x0056BC50` 的调用点（Cell `0x00481884`、Foot `0x004D8657`/`0x004D8664`、House 重建 `0x005094BE`/`0x0050957C`）；内联读取（`0x0056BCD0`、`0x00585F40`、层级种子）仍用原版索引，因此每第四行之后，威胁会落在它们读取的格子之外。只影响电脑的威胁图 |
| `0x5CB0B1` | `1005D020` | 性能计时器为零 | 不适用：CRT |
| `0x5F6515`, `0x5F6560` | `1005C1A0`, `1005C240` | 平方 XY 距离用 64 位计算，并钳到 `INT_MAX` | 已移植：`util::native_coord::squared_xy_distance`（队伍招募/集结中心、停靠搜索） |
| `0x5F698F` | `1005CE70` | GetCell 跳过重复查找 | 不适用：无行为变化 |
| `0x5F77F0` | `1005CE80` | 格 SHP 用 `delete` 释放 | 不适用：内存 |
| `0x621B80` | `1005C720` | FillRect 裁剪到表面 | 表现层 |
| `0x62A2F8` | `1005CF20` | 受害者向上两级死亡时，寄生体会像炸弹一样从受害者身上掉落 | 已移植：`parasite::parasite_pointer_expired`（无测试：寄生体夹具） |
| `0x62C2ED`, `0x62CDE8` | `1005CFE0`, `1005CFA0` | 毒气与火焰粒子把 Techno 所有者及其阵营记为攻击者 | 已移植：`particles::gas`、`particles::fire`（无测试：仅归属） |
| `0x65D8FB`, `0x65EC4A` | `1005D170` | 增援（动作 7、80、107）需要已存在的阵营，而不是多人局中被击败的 `Player@X` | 已移植：`team_script_vm::reinforcements`（无测试） |
| `0x671152` | `1005D040` | PrismSupportModifier | 先前已移植（`ruleset`） |
| `0x69281E` | `1005C790` | 电源开关键的光标动作 | 已移植：`app::input::power_mode::admits`（[ares-commands.md](ares-commands.md)） |
| `0x699C1C` | `1005CA80` | 在文件之间清空 PKT INI | 不适用：加载器管线 |
| `0x6B7D50` | `1005D0A0` | CountDockedSpawns 把计时器已停止的死节点也算进去 | 表现层：只有格、NoSpawnAlt 与数字显示读它 |
| `0x6E20D8` | `1005D150` | DestroyAttached 遇到存活的接收者会跳过，而不是继续循环 | 已移植：`trigger_runtime` 动作 32（由 `destroy_attached_*` 测试覆盖） |
| `0x6F661D` | `1005D280` | 已死建筑的最后一格血条显示红色 | 表现层 |
| `0x6F7561` | `1005C450` | InRange 对飞机发射者的平面分支（原版测的是 AircraftType） | 已移植：`in_range::direct_reaches` |
| `0x6FA2C7` | `1005D330` | 敞篷运输载具的乘员不再画在动画之后 | 表现层 |
| `0x6FC339` | `1005D200` | 来自 Gunner OpenTopped 运输载具的 Temporal 射击需要自己的 TemporalImUsing | 已移植：`fire_error` T22（无测试：需要火力查询夹具） |
| `0x6FCA30` | `1005D2B0` | DecloakToFire：隐形运输载具的乘客回答 CLOAKED | 已移植：`fire_error` T48（无测试） |
| `0x6FCF53` | `1005D320` | Assign_Target(NULL) 保留 CurrentBurstIndex | 已移植：`concrete_effects::represented_assign_target_admitted` |
| `0x700E47` | `1005D1C0` | 下落中或正在传送进来的单位不能展开 | 已移植：`deploy::can_deploy_slash_unload` |
| `0x707A47` | `1005D2E0` | 过期时清除 LastTarget | 不适用：VERA 不保留 LastTarget |
| `0x707B09` | `1005D300` | 控制者过期时清除 MindControlledBy | 不适用：悬空指针防护；捕获管理器的释放会清掉 VERA 的 id 链接 |
| `0x70CBDA` | `1005D260` | 轨道炮线伤害记到发射者阵营 | 已移植：`railgun`（无测试：接收方本就从存活发射者推导） |
| `0x7119D5`, `0x716D98`, `0x717823`, `0x717855` | `1005D350`, `1005D390`, `1005D3C0` | 无初始化构造函数与调色板指针重置 | 不适用：存档/读档管线 |
| `0x715857` | `1005D380` | 调色板上限 | 先前已移植（`ruleset`） |
| `0x71810D` | `1005D3E0` | 已停用或断电的传送者拒绝 Move_To | 已移植：`teleport_movement::teleport_move_to` |
| `0x718871` | `1005D420` | 两栖或 WaterBeach 移动区的单位在时空传送后浮起 | 已移植：`teleport_chrono::chrono_post_warp_validation`（无测试：时空夹具） |
| `0x71AA52` | `1005D470` | 被传送走的对象在 UnInit 前清 IsAlive | 不适用：驻军指针的崩溃防护 |
| `0x71AF2B` | `1005D460` | 无法被扭曲的 Temporal 目标 | 先前已移植（`temporal`） |
| `0x72920C` | `1005D500` | 没有目的地的掘进单位会停下 | 已移植：`tunnel_process::tunnel_pre_dig_in` |
| `0x730DB0` | `1005CAF0` | Guard 键只命令玩家自己可控的对象 | 已移植：`world_commands::area_guard_key_command`（无测试） |
| `0x730EE5` | `1005D110` | Stop 键跳过狂暴对象 | 已移植：`app::input::dispatch::stop_qualifies`（无测试） |
| `0x737CE4` | `1005D5E0` | 停在船坞里的舰船会受伤 | 已移植：`world_receiver`，经 `production_spawn::unit_war_factory_contact`（无测试） |
| `0x73D81E` | `1005D5B0` | `Gunner=` 运输载具保留最后一位乘客（不是带炮塔的那个） | 已移植：`transport_unload` |
| `0x73F7DD` | `1005D550` | 只有盟友建筑的贴边可通行 | 已移植：`object_entry` |
| `0x7440BD` | `1005D610` | 被移除的 Unit 会离开它的坦克掩体 | 已移植：`lifecycle::techno_limbo_with_context`（无测试） |
| `0x749088` | `1005C9C0` | UnitTracker 计数器钳到 512 | 不适用：VERA 不用的分数计数器溢出防护 |
| `0x74A884` | `1005D640` | 体素动画弹跳：每个对象各自复制 Damage，先读下一个，跳过 | 已移植：`voxel_anim_effects` |
| `0x75F46E` | `1005D7A0` | 波浪只会摧毁带 `Wall=yes` 弹头的墙 | 已移植：`Simulation::commit_logic_wave_damage_request` |
| `0x7BB445` | `1005D7D0` | 锁定失败时绘制椭圆 | 不适用：表面管线 |
| `0x7272B5` | `1005E2B0` | 触发器点到未知阵营时得到空 | 等价：`map::triggers` 把负索引解析为无阵营 |
| `0x41088D` | `1005E230` | 类型 ID 超过 24 字符时的消息 | 不适用：诊断 |
| `0x42461D`, `0x42463A`, `0x48A507`, `0x6CF3CF`, `0x7077EE`, `0x71A922` | — | Ares 0.A 有、3.0 DLL 没有的钩子 | 不适用：3.0 中不存在 |
| `0x44A03C`, `0x739956`, `0x519FF8` | — | 3.0 中移出 Bugfixes.cpp 的 0.A 钩子 | 此处不适用：现位于 `Ext/Techno/Hooks.cpp` 与 `Ext/Infantry/Hooks.Saboteur.cpp` |
| `0x66D55E` | `1005BB00` | Buf_General：`[General]` 的空投、AnimToInfantry、Secret*、HarvesterUnit、BaseUnit、PadAircraft、Shipyard、RepairBay、WeatherCon* 与 BridgeExplosions 列表先经 ParseList 读取：0x800 缓冲区、仅 Find（未知名称被丢弃而不分配）；`*ParaDropNum=` 走 ParseList<int>（`1005B030`），转换不了的标记会被丢弃 | 已移植：`native_processing::allocate_general_references`、`ParadropList::read_counts`；DefaultMirageDisguises 的原始读取仍在其后执行并替换它 |
| `0x67062F`, `0x66FA13`, `0x66F7C0`, `0x66F589`, `0x66F34B`, `0x66DD13`, `0x66DB93` | `1005BA30`, `1005BDF0`, `1005BDB0`, `1005BE00`, `1005BDD0`, `1005BE10`, `1005BA40` | 跳过这些列表原有的 0x80 FindOrAllocate 读取（Buf_PPA 恢复 PrerequisiteProcAlternate，Buf_RepairBay 恢复 NoParachuteMaxFallRate） | 随 `0x66D55E` 一并移植 |
| `0x66BC71` | `1005BA50` | Buf_CombatDamage：Scorches..Scorches4 与 SplashList 经 ParseList 读取 | 已移植：`native_processing` 的 CombatDamage（仅 Find 的 Scorches 读取不分配任何东西；VERA 没有 Scorches 消费方） |
| `0x672B0E` | `1005B830` | Buf_AI：二十个 `[AI]` 建筑列表经 ParseList，AIForcePredictionFudge 经 ParseList<int> | 已移植：`allocate_ai_references`、`GeneralRules::ai_force_prediction_fudge` |
| `0x7125DF`, `0x713171`, `0x713C10` | `1005BF90`, `1005C020`, `1005C040` | TechnoType 的 DamageParticleSystems、DestroyParticleSystems、Dock、DebrisMaximums、DebrisTypes、DebrisAnims 在 `0x7125DF` 经 ParseList 读取；其后的 Dock 与粒子系统读取被跳过 | 已移植：`process_techno_base`、`ObjectType::debris_maximums` |
| `0x75D660`, `0x75DAE6` | `1005C080`, `1005C0E0` | WarheadType 的 AnimList、DebrisMaximums、DebrisTypes 在 `0x75D660` 经 ParseList；其后的残骸读取被跳过 | 已移植：`process_warhead_family`、`WarheadType::debris_maximums` |
| `0x772462` | `1005C0F0` | WeaponType 的 `Anim=` 经 ParseList | 已移植：`process_weapon_family` 保留 0x800 的 ParseList 缓冲区，但像原版 gamemd 一样用 FindOrAllocate 解析名字，而不是沿用 Ares 的仅查找丢弃；因此没有 `[Animations]` 条目的 `Anim=` 也会加入 Animation 族并在下一个 Process 遍读取其 ART 数据（#5711）；Ares 模式下随后执行的弹头 `AnimList=` 现在也能找到武器族刚分配的名字 |
| `0x511D16` | `1005BE70` | 国家的老兵列表经 ParseList | 先前已移植（`process_house_family`） |
| `0x4750EC`, `0x475107` | `1005BED0`, `1005BEF0` | ReadHouseTypesList（Owner、RequiredHouses、ForbiddenHouses、SecretHouses）读进 0x800 缓冲区 | 已移植：`object_type` 的阵营列表；残留：`phobos` 构建中 Phobos 的 `SuperWeaponSidebar.*Houses`（同一读取器）在 Ares 生效时仍用 0x80 |
| `0x47527C`, `0x475297` | `1005BED0`, `1005BEF0` | GetAlliesBitfield 缓冲区 | 先前已移植（`read_houses_list`） |
| `0x7274AF`, `0x7274C8`, `0x727529`, `0x727544` | `1005BED0`, `1005BEF0`, `1005C070` | 触发器 `[Events]`/`[Actions]` 行读进 0x800 缓冲区 | 不适用：INI 加载器（`0x00525A60`）只保留一行的 511 字节，值永远填不满原来的 512 字节缓冲区 |
| `0x6A9348` | `1005BF00` | 建造图标工具提示用 `_TRUNCATE` 格式化 | 不适用：缓冲区防护；VERA 用 String 构建工具提示 |
| `0x70CAD8` | `1005BF80` | 触地的轨道炮线不再在此处触发可摧毁悬崖的塌陷 | 已移植：`railgun::line_damage` |
| `0x489562` | `1005BE20` | DamageArea 在命中格子投可摧毁悬崖（RandomRanged(0,99) < CollapseChance），位置在空中的接收者之后、扩散遍历之前 | 已移植：`world_receiver::collect_area` |
| `0x48A634`, `0x5FF86E`, `0x422FCC`, `0x550BCA`, `0x62CEC9`, `0x6D7847`, `0x420F40` | `1005E090`, `1005E190`, `1005E020`, `1005E0B0`, `1005E170`, `1005E1B0`, `1005E000` | 细节特效（弹头闪光、聚光灯、动画、激光、粒子、像素闪光、alpha 形状）在帧率达到游戏速度目标时保持开启（`RulesExt::DetailsCurrentlyEnabled` `1002A6C0`：在询问 Rules 的迟滞之前先看 `fps >= 60/clamp(GameSpeed,1,6)`） | 表现层：未移植；`app::presentation::detail::DetailState` 没有游戏速度输入 |
| `0x551A30` | `1005E0D0` | Ground 层单趟相邻 Y 排序改为每帧对该层十五分之一做完整 `std::sort`（`CurrentFrame % 15`，四分之一块重叠，最后一个窗口到末尾） | 不适用：VERA 的模拟让 Ground 保持无序，其画面每帧排序整层（`Simulation::ground_draw_order`），本修复正接近这一做法 |
| `0x5F6612` | `1005E140` | UnInit 只在 Limbo 失败时才宣布对象过期；Limbo 成功时它自己的 Destroy(1) 广播才是唯一一次 | 残留：VERA 保留两次广播及其相对 Limbo 各步骤的顺序；只有监听者对重复或较早广播敏感之处（死亡建筑的动画槽）才会显出差异；属独立的生命周期机制 |
| `0x725A1F` | `1005E040` | `[General] Behind=` 动画过期不会通知动画监听者 | 不适用：只有其所有者持有 Behind 动画，且所有者在销毁前就先丢弃它（`techno_ai` 的背后指示器） |
| `0x6F90F8`, `0x707EEA`, `0x70133E`, `0x458E1E` | `1005E210`, `1005E1D0`, `1005E1F0`, `1005E070` | `max`/`min` 宏不再两次调用 GetWeaponRange / GetFoundationWidth | 不适用：结果相同（`70133E` 的第二次乘客扫描算出的最小值相同） |
