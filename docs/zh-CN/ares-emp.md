---
layout: default
title: "Ares 地面、机载和建筑电磁脉冲"
lang: zh-CN
---

# Ares 地面、机载和建筑电磁脉冲

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏启用 Ares（[Ares](ares.md)）时，每个构建都会运行这条链。其他游戏不使用这些扩展键，也不运行它的 Bullet/AI 生产者。它覆盖每一种 `Foot` 受害者：`Drive`、`Walk`、`Hover`、`Ship`、传送、`Fly`、`Jumpjet`、火箭和隧道移动者，人类或 AI，在队伍内外，带 Spawn、Slave 或 Capture 管理器，被磁控管定住或被时间扭曲的受害者，矿车，坠落和被精神控制的受害者，以及 `EMP.Threshold` 致死。它接纳每一种易受 EMP 影响的建筑：耗电建筑、雷达和 SpySat 提供者、工厂和建造场、Gap 发电机、超级武器、PowersUnit、传感器、克隆、LaserFence、特斯拉充电、可驻防、取消部署和棱镜连接建筑。它放过坦克掩体里的坦克，并对玩家矿车和基地的命中发出通告（announceAttack）。

## 建筑种类

IsTypeEMPProne（内联于 isEMPImmune10062D90）在以下情况让 BuildingType 易感：以正耗电供电，或类型为 Radar、SuperWeapon/SuperWeapon2（已解析索引）、UndeploysInto、PowersUnit、Sensors、LaserFencePost 或 GapGenerator；InvisibleInGame 永远不易感。显式 `ImmuneToEMP=no` 会让其他任何类型易感（战争工厂、克隆缸）。除 Radar/SpySat 和 LaserFencePost 外，交付体和效果体都不再测试建筑种类：每种后果都是 gamemd 共享所有者对“已 Deactivated、已 DisableStuff、不可运行且阵营会重查科技树和电力”的建筑所做的那一套。VERA 接到这些所有者：

- 工厂和建造场：Ares Deactivate1004CDC0 与 Activate1004CCB0（钩子 70FC90/70FBE0）在状态转换时刷新建筑的工厂队列（UpdateFactoryQueues10013250 -> Update_FactoriesQueues509140）。Ares FindFactory10020D40 把已 Deactivated 的工厂视为离线，因此工厂处于 EMP 时生产暂停，重新激活后挂起解除。UpdateConstructionOptions 的钩子 4456E5 在阵营科技遍历中丢掉 EMP 工厂的建造图标；放置和 Ares CanBuild 保留各自的答案（AtLimit，而不是 No）。两个钩子还会在 IKnowWhatImDoing（A8E7AC，VERA 的对象放置范围）抬起时跳过激活音效。电脑工厂自己的生产（Factory_AI4500F0）读不到停用状态，继续建造，与 gamemd 相同。
- Gap 发电机：DisableStuff452480 在命中时移除缺口；下一次运行状态采样（43FB20 -> 4549B0）在到期后恢复它。
- 超级武器：Ares 用 GetSuperWeaponStatuses10038F10 取代阵营 Super 遍历（钩子 50AF10、10039450；授予 10039580）。其提供者只有在 HasPower、无 EMP 且有操作员时才供电（10062F50），并且只有在未被扭曲出、当前和排队的建造/出售都不进行时才 Charging。IsPowered 类型在没有已供电提供者（或电力不足）时保持挂起，其他类型在没有 Charging 提供者时挂起。原版遍历从不挂起非 IsPowered 的类型。
- PowersUnit：运行状态下降沿会失去阵营的供电中心（LostPoweredCenter50E0E0），机器人离线；到期后的上升沿把它们带回（50E010），并且 Ares PoweredUnit100454F0 拒绝 EMP 下的中心。
- 克隆缸：KickOutClones 的 lambda100112D0 跳过不可运行的缸。
- 特斯拉线圈：Is_Operational4555D0 拒绝 EMP 建筑，无论其充电器如何；共享的开火错误（6FC2E0）拒绝其射击。
- 可驻防建筑：驻军留在里面；建筑开火也走同一个开火错误。它们的点击分支是停用光标链（[ares-cloak-power.md](ares-cloak-power.md)）。
- 可取消部署的建筑：取消部署途中被命中的建筑不会被停用（Selling，10062D60）；Mission_Selling 的钩子 44A04C（10053D60）把建筑的计数器和闪光类型交给单位，前提是该类型不是类型默认值（10062F70），单位在下次 AI 访问时停用。
- 棱镜塔：转发网络中的塔会在下一次运行状态采样时退出网络（Ares10016950，钩子 454B3D），如同离线。
- LaserFencePost：DisableEMPEffect100627F0 也会在没有电力时启用其 `Stuff`。两个 `Stuff` 主体都调用的栅栏重算 4533A0 没有 VERA 移植，因为 VERA 不建造任何栅栏段。

UpdateSparkleAnim10062FD0 以 ZAdjust -1024 绘制建筑的闪光。

## 独立供电建筑

Building 路径使用同一套私有的 `EmpState`、阵营和动画所有者。Installed10062B40 弄脏 House+1FC/+5778，通过原始 452480 禁用 `Stuff`，并在共享 Deactivate/ResetOrdersToGuard 全程保留 Focus+218。`BuildingOnline`+660 保持独立、不变。只有首次激活才执行这些 House/`Stuff` 转换，并最初保存原始 LastMission；非零刷新和上限命中保留它们。现有 4555D0 运行状态适配器现在读取共享 EMP 计数器，因此开火准入、目标准入和供电槽消费者看到同一个值。现有 Building GetFireError 和延迟开火调用者仍是开火权威。首次命中和延迟准入都用现有的任务有效选择器 5B3040：存在当前任务时取当前，否则取排队任务。刚 Unlimbo、current=-1 且排队 Construction18 的建筑保留该队列；LastMission 仍记录原始当前任务，而不是有效任务。一旦延迟受害者的有效任务允许停用，AI 尾部 10053E1A..3E 就保存原始当前任务，只调用共享 Deactivate。它不重复阵营失效/DisableStuff，也不重复首次命中的 Building Focus 保存/恢复；因此共享 Stun 会在该延迟路径上清掉 Focus。

Building43FE56 调用通用 Techno AI。其类别分支 6FABBC..C2 只跳过通用 Stage 推进（现有 UpdateAnimation4509DE 所有者已经推进过），然后到达 flash6FAC31 和尾部。Structure 调用者现在使用与 `Foot` 相同的 post 所有者，取代它原先的手动闪光；它既不能第二次推进 Stage，也不能闪两次。安装版 Ares 钩在同一到达点取代原始 6FAF0D 的计数器尾部，位置在 Building 专有的加特林、维修和工厂尾部之前。单凭原始计数器主体，并不能确立一个活跃的原版正计数器生产者，也不能确立一个原版错误。

Expiry100627F0 在阵营失效之前采样运行状态。全功率通过 452410 启用 `Stuff` 并重新激活，保留 Focus。低功率到期会退掉 EMP 闪光，但让 `Stuff` 保持禁用、Techno 保持停用。电力恢复后，通过下一个 Building 运行状态边沿恢复保留的供电槽；随后真正的通用 Techno 头部 1004B528..575 重新激活。后一条路径不 EnableStuff，也不保留 Focus：共享 Guard 重置会清掉它。Structure 缺少 100628B2 处测试的 `Foot` 标志，因此 AI 和人类建筑都不会排队地面单位的 Hunt 恢复任务。

效果前的坐标 100536E0/10053727 是扩展效果专用的局部坐标；原始伤害保留自己的命中点。其中 10053660 蹦床调用现有的平面 Distance_To5F6440 所有者，忽略 Z，并折算目标建筑的地基。严格距离 <64 会重读目标 GetCoords+48，而不是 Building+A4 或 TargetCoordOffset。距离 API 现在从同一 Abstract ID 空间解析来源身份，包括 Bullet 保留的 Location；原先六个 Techno 来源调用者仍读取各自原来的实时接收者。没有引入第二套距离内核或坐标缓存。八个原始调用者切片控件固定 63/64、高 Z、地基折算边界、非零目标偏移、目标缺失，以及与 Bullet Location 不同的传入命中。它们在效果生产者之前停下，不构成完整的 AttachEffect/武器等价。没有保留 Bullet 的裸组件爆炸和共享虚拟单元格路线保留各自的显式命中；它们其余的指针/调用者行为在这条普通实时父链之外（边界/临时目标频率未测量，可能存在局部效果中心差异）。

[native corpus](../../tools/rules_oracle/ares_emp.json) 增加了四种免疫、三种地基/收集器、四种连接建筑历史和一种有界暂停/计时器控件。这些历史执行原始 Stun70F850、选定的 Building 导航/目标设置器、AssignMission5B2FD0 和安装的激活钩子，包括非空供电槽 3。生产者提供的 House 脏标记确认和任务输入变更仍是显式夹具输入。它界定的是这条无管理器路径上的 RNG/Detach 调用，而不是整件武器的对等性。`ares_emp_building_native_admission_refresh_and_slot_lifecycle` 使用这些控件，外加两个原始有效获取器/延迟历史。它们使用实际的 Construction18，把当前 Move2 与排队的 Construction 对比，并比较已确认的 House 脏旗、原始 LastMission、已清除的 Focus、任务计时器、保留的供电槽和未动的 RNG。它们提供的队列变更仍是显式输入，而不是完整的玩家放置回放。现有的生产 Unlimbo -> Enter_Idle_Mode44D6A0 队列所有者确立 current=-1/排队 Construction 从何而来。父 Bullet/真实 AI 测试还连接了拒绝开火、低功率到期、下一头部恢复和恢复后的塔射击；合成图像边界不是原版绘制比较。服务端 Rust 检查与发布版生产捕获是分开的验证步骤，不属于本机语料库声明。

Airburst 子扇和 AttachEffect 仍是独立的全武器残留。父级 `Airburst=yes` 仍只进入现有爆炸接收器一次，EMP 在普通伤害和后面的原生 Airburst 尾部之前运行；缺少子扇消费者并不能成为抑制父级 EMP 的理由。上述建筑种类由各自的所有者覆盖，而不是由这个连接样本覆盖。正电力输出建筑（包括显式 ImmuneToEMP=no 的提供者和升级添加的输出）不在负电力塔比较的覆盖范围内。它们的 EMP/输出核算和下游阵营效果仍未证实；频率未知，显式使用可能暴露不正确的电力可用性。不能从这个覆盖缺口推断原生免疫/输出行为。

## 空降受害者和管理器

Delivery10062320 把首次激活交给 enableEMPEffect10062B40。GetHeight 大于 0 且未被磁控管定住（Foot+6AD）或放下（+6AE）的 Aircraft 立即坠毁：计数器保持写入，63/62 事件仍会触发，随后 TechnoExt::Destroy10044300 以开火者为杀手和阵营将其杀死（C4 弹头，忽略防御）；没有闪光，也不停用。其他每一次首次命中都会保存 LastMission，放走时间扭曲者，释放磁控管定住的对象，把 `Foot` 移出队伍（LiberateMember(-1, false)），停用（重新选择被选中的受害者），释放 CaptureManager 的受害者，用开火者运行 updateSpawnManager10063070，并暂停 SlaveManager 的 AI 计时器；这些就是 PoweredBy 的 EnableEMPEffect2 也在使用的共享所有者（`sim::powered_by`）。EMP 下，updateSpawnManager 会销毁状态为 1..4 的单位的每个火箭节点（+14），并暂停 SpawnTimer 和 UpdateTimer；DisableEMPEffect100627F0（自然到期或治疗命中）会在闪光和 AI 恢复之前恢复它们和从属计时器。在任何让计数器保持为正的交付之后，一旦实时计数器超过 |Threshold|，内联的 EMP.Threshold（TechnoTypeExt+13C）就会摧毁受害者：正阈值始终如此；默认值 -1 时只在 IsInAir、没有降落伞、未坠毁，且对 `Foot` 而言未被磁控管定住或放下时如此。因此默认情况下，空中 Jumpjet 被命中超过一帧就会死亡，而在 EMP.Threshold=0 时留在空中保持停用。回归 `ares_emp_flying_aircraft_crash_and_airborne_jumpjet_threshold` 和 `ares_emp_spawner_loses_flying_rockets_and_holds_timers_until_expiry` 覆盖这两条路径。已着陆的 AI Aircraft 或 Jumpjet 的地面恢复，与 AI Drive 一样排队 EMPAIRecoverMission/Hunt。

## 每种移动者、矿车、坠落和被控制受害者

Delivery10062320 不测试移动者，Rust 准入也不测试。每个被接纳的移动者只到达共享所有者：Deactivate 的 Power_Off（Hover 的 override516BF0 让它旋转并落定；Fly 的 4CFD20 让正在移动的已着陆 Aircraft 旋转），TechnoClass_Update1004B320 的 Ares 停用单位停止，Teleport 的已停用 MoveTo 拒绝 1005D3E0，以及对飞行中的 Aircraft（包括 V3 或 Dreadnought 火箭）而言 enableEMPEffect10062B40 的坠毁。坠落物继续坠落，因为 ObjectAI5F3F11 不测试停用，并离线着陆；其座舱盖使它免于阈值的空中分支。被精神控制的受害者保留其控制者；其所有者是控制者的阵营，因此电脑控制者的受害者会以 Hunt 恢复。隧道移动者保留基础 Power_Off 和一个不测试电力的 Process（0x728E30）。Deactivate 的 ResetOrdersToGuard（0x70F850）清除其目的地（vt+0x480，值为 null，单位设置器 0x741970），从而到达其 Stop_Moving（0x728C00）：一次挖掘变为 DugOut，一次下沉变为 PreDigOut，因此它在表面上结束挖掘。位于单元格之下者不在任何单元格列表中（标记 UP），且低于高度 0，因此两条聚集通道都不会到达它。

EMP 下的矿车不绘制采矿叠加层：UnitClass_Draw_OreGatherAnim（Ares.dll `10053E50`，钩 `0x0073D219`）在原版拒绝条件中加入 IsUnderEMP（vt+0x37C），再绘制叠加层（`app::presentation::instances::units` 中的 `harvest_overlay`）。

DisableEMPEffect100627F0 的 `Foot` 尾部（100628B2..10062972）是一个所有者 `recover_ares_emp_foot_mission`，PoweredBy 的 DisableEMPEffect2 10062650 用 Hunt 调用它：无人驾驶的 `Foot` 排队并启动 Harmless；Unit Harvester（Type+E0E）或 ResourceGatherer（+5EC），无论人类还是电脑，排队并启动其保存的 TechnoExt+14 LastMission，保存的 Guard 则启动 Enter（100628DF..10062911）；任何其他其阵营没有人类控制的 `Foot` 都只排队恢复任务而不启动。War Miner、Chrono Miner 和 Slave Miner 走矿车分支；在此之前，Slave Miner 走电脑 Hunt。

Radar 或 SpySat 提供者走独立建筑路径。两个效果体都会为 Radar（+16A4）或 SpySat（+16A5）类型弄脏 RecheckRadar（House+5779），无论电力如何都在 10062B73..10062B91 启用、在 10062840..1006285E 禁用，并且阵营的雷达和 SpySat 扫描（Ares10024550/10024620，钩子 508EBC/508F91）跳过 EMP 的提供者。Radar 类型无需耗电即可易感（IsTypeEMPProne 内联于 10062D90）。

## announceAttack

enableEMPEffect10062B40 以 announceAttack10062150 结束。原生先测试 Owner == PlayerPtr（10062162）；Rust 测试所有者是否为人类阵营，因为 House Tags 的 NotifyUnderAttack 抬起状态是每个对等端共享的状态，而应用只为本地所有者播放雷达事件和 EVA。有多名人类时，原生只在受害者的客户端上抬起这些 Tag，本实现有意不复现。采集建筑（Type+5EC）和 Unit Harvester 或采集单位在 GetMapCoords41BEA0 处获得 CreateRadarEvent(4)，并触发 `EVA_OreMinerUnderAttack`（100621F9..1006222C），没有警报、盟友线或 Tag。另一栋既不是 Insignificant（+232）也不是 BaseNormal=no（+154F）的建筑会为 PlayerPtr（100621B3..100621CB）获得 NotifyUnderAttack4F93E0：基地提示、警报和 House Tag 事件 6，但没有盟友线，因为只有所有者的客户端会调用它；1x1 的可取消部署建筑立即返回（4F93EB..4F93FB）。Malicious 钩 10053980 读取全局唯一由 ReceiveDamage 设置的集合（100536A0），因此播放自己的线路。坠毁的飞行 Aircraft 在通告之前返回。`UnderAttackLine` 记录哪次调用抬起了警告；现有的伤害和时间生产者保留各自的记录。

## 输入与状态归属

`RulesPassProcessor` 在 RULESMD、可选 LANGRULE、选定模式和场景的读取过程中保留每个到达的 TechnoType/弹头扩展，然后投影到对应的不可变 `ObjectType`/`WarheadType`。缺少的段会跳过该遍。`ini_value` 拥有共享的 Ares 整数、binary64/百分比、可空 bool 和 int-or-bool 阈值读取器。构造函数默认值为 Duration=0、Cap=-1、Modifier=1、Threshold=-1、未设置 ImmuneToEMP、未设置可空 Type 闪光。老兵和精英 EMPIMMUNE 标志在空读取时各自独立保留，在非空逗号分隔读取时替换自己的层级。

`EMP.Sparkles` 查找现有 AnimType，不分配。未知或空值保留先前的绑定；显式 none 清除它。实际选择顺序是弹头闪光、可空 Type 覆盖、保留的 `[General]EMPulseSparkles`。显式为空的 Type 覆盖会阻止该回退。General 指针使用现有 RulesClass 指针读取器/保留器。同样的保留弹头、Type 和 General 名称，只有在按 Ares 方式读取的游戏里才进入 `effect_asset_catalog::anim_class_roots`。应用现有的宽容 SHP 绑定器在 Anim 构造之前提供它们的物理帧边界；其调度器绑定集合还提供渲染器的效果图集根。仅按名称存在的 ART 元数据不提供这些边界。这是新 Ares 生产者的必需依赖，而不是关于活跃原版 EMP 路径的声明。

现有全局 `AresGlobalControls` 所有者保留可空 `[CombatDamage]EMPAIRecoverMission`。构造函数 1002A360 初始化其 value0 和 present=false。无条件、早于 Type 数据的读取器 679A15 -> 1002B356 -> 1002AB60/1002AECF 使用 ReadString2048 和现有的命名 Mission 查找 5B3910。缺失、空和无效值在 RULESMD、LANGRULE、模式和场景各遍中保留先前选择；命名值设置它。数字字符串和 `none` 不是任务别名。此读取不同于更早的 Process 入口阶段门控 GlobalControls 读取。新的 Rules 构造/重置会清除该可空设置；同一所有者提供规则兼容性哈希。

`GameEntity::EmpState` 私有拥有 Techno+504、持有的 Anim 引用和 LastMission（构造函数 -1）。现有 Deactivation 拥有共享离线锁存、移动电力和 ResetOrdersToGuard；动画的构造、所有权和退出仍留在 AnimClass。`EntityStore::hold_emp_sparkle` 把闪光存在其持有者上，并更新动画持有者索引。AnimPointerExpired 清除匹配的引用。Limbo 不清除、也不推进计数器。销毁使用现有的对象/附加动画生命周期，没有发明 EMP 析构动作。

## 关联行为

安装的 Ares Bullet46920B -> 100536E0/10052870 在辐射之后、专有特殊/普通伤害（包括 Damage=0）之前运行。地面收集使用现有 CellClass 占用和虚拟 GetCoords 所有者、安装的 10035AC0 光标、完整 XYZ 截断和带符号的原生 UniqueID 集合顺序/去重。它不会为每次命中扫描世界中的每个实体。

Delivery10062320 应用来源定向的联盟/可空所有者过滤、活跃铁幕、扭曲、类型/等级免疫和原生 abs(verses)<0.001 门。Verses 是准入测试，不是持续时间缩放。只有正持续时间才使用 Type 修饰符；原生有符号整型转换和上限控制保留的计数器。首次活跃转换保留选择，在当前任务允许时调用现有 Deactivate，并最多创建一个附加闪光。重复的上限命中不会重复停用或构造函数工作。上限分支在原始 min/max 顺序内保持带符号回绕加法：正溢出不会错误地清除已经更长的效果，cap0 下的非正增量会清除它。当刷新改变活跃计数器时，只有显式弹头闪光才能构造替代品。Type/General 回退属于首次激活；已过期的回退在刷新时仍然不存在。

同一交付拥有附加对象 EMP 触发事件。首次激活时它抬起 63（Under EMP By House），然后 62（Under EMP）；清除计数器的治疗命中先运行现有禁用所有者，然后抬起 65（Removed EMP By House），接着 64（Removed EMP）。自然倒计时到期不会抬起任何移除事件。每次抬起都解析当前 Tag，调用者在通用事件之前重读 Alive，以便同步死亡或 Tag 分离生效。现有 Tag/Trigger 所有者评估这些偶发、非持久事件：受影响的 Techno 与抬起的种类必须匹配，当前计数器对 62/63 必须为正、对 64/65 必须为非正，63/65 还会把来源的原始 House 数组索引与事件参数比较。它们既不用国家查找，也不用 Player@X 转换。原生通用闪光尾部在 Tag 回调之后仍会运行；它查询实时计数器和持有的动画。原始 Ares3.0 指令：delivery100624C5..10062563、Tag 蹦床 10025FA0 -> gamemd6E53A0、谓词 1004F7DC..1004F870、标志 1004F6A0 和持久化 1004F610。正式发布的 Ares.dll.inj 在 71E949 安装谓词、在 46920B 安装交付。这些是独立读取的控制流结论，并有针对来源过滤、两组事件、回调死亡/分离和自然到期排除的生产回归。

实际的 Techno AI 尾部 6FAF0D -> 10053DF0 每访问一个对象就递减一次。有效的 Unload、Construction 和 Selling 会推迟停用。稍后的普通任务可以停用，而不会恢复选择或重复首次命中建筑的副作用。电力允许时，到期会调用现有 Reactivate/Guard 行为；它不会恢复旧的人类移动或攻击命令。它结束持有 Anim 的剩余循环并释放引用，而不是硬删除动画。控制、开火错误和隐身消费者读取同一个计数器。运行时校验和与当前布局快照包含其状态；规则兼容性包含有效扩展字段。此改动不承诺旧的二进制存档布局兼容。

在该到期前缀之后，安装的 disable100627F0 的 1006293A 块使用现有 ControlledByHuman50B730 决策。普通 AI Drive 受害者通过现有 QueueMission5B35E0 所有者（force=false）排队配置的恢复任务，未配置时排队 Hunt15。它不 Commence、不恢复保存的旧命令、不重置计时器、不抽取 RNG。同当前任务的 Guard 队列保留原有的队列/旁路保护。战役的 PlayerControl 算作人类；非战役模式只有 IsHuman 标志算。人类受害者跳过这个块。

该功能还通过 Activate1004CCB0 的准入扩展现有共享 `techno_reactivate` 所有者。选定的普通实时 `Drive`/`Walk` 路径在 Techno70EFD0 报告正 EMP 时否决；PoweredUnit100454F0 还要求现有阵营建筑顺序中存在无 EMP 且计数匹配的 PowersUnit 建筑。该门在命令、移动或声音改变之前，保护供电中心恢复调用者以及 EMP 到期。EMP 调用者不再重复较弱的聚合计数检查。其他游戏保留原始 70FBE0 行为。Unit746C90 独立的 DeathFrame 覆盖和自定义 PoweredBy/其他扩展依赖在这条普通实时受害者链之外。

现有 Unit `can_deploy_slash_unload` 所有者应用正 EMP 虚拟否决 700E47..700E53（实时 Unit746C90 -> 70EFD0）。这在 MCV 转换可能丢弃 EMP 受害者之前，通过同一 Deploy7393CC 调用者保护已经开始的人类卸载和自主 AI 部署。其他游戏保留现有构造函数零路径；不能从这个共享原生消费者推断活跃原版 EMP 生产者的可达性。单独的 DeathFrame 虚拟覆盖仍在普通实时地面链之外。

光标停在自身上方时，被 EMP 的 `Deployer=` 步兵会在其 What_Action 开头回答 NoDeploy（InfantryClass_GetActionOnObject_EMP 10053DB0，钩 `0x51E3B0`），无论是否联机，且早于 Deactivated 钩（`0x51E440`）：`ares_emp_deployer_refuses_itself` 给出光标，由于没有到达 Ares `Cursor.*` 钩，这是原版光标，点击随后调度它（`ares_head_hook_selection_click`），所以点击不会命令他做任何事，并保留选择。部署键询问 CanDeploySlashUnload，而不是 What_Action。

## 可复现证据与界限

安装的 DLL SHA256 由生产者和语料库固定。确切的条目、未触碰代码的守卫、传输替换和重放命令在 [`ares_emp.meta.json`](../../tools/rules_oracle/ares_emp.meta.json) 中。输入可执行文件身份和重放回执私下保留；可执行字节不分发。现有 [`ares_emp.py`](../../tools/rules_oracle/ares_emp.py) 生产者在 [`ares_emp.json`](../../tools/rules_oracle/ares_emp.json) 中记录原生读取器、上限、交付、收集器、AI、闪光和指针到期的执行。原始 Deactivate、Reactivate 和 Anim 构造函数内部在该测试架中声明为下游服务边界，未经其连接样本认证。Rust 链调用它们现有的所有者，而不复制这些实现。`activation` 控件还执行安装的 Activate 导出、实际的 Unit/Building EMP 虚拟叶，以及它的 PoweredUnit 建筑扫描。它们使用显式普通 DeathFrame=-1 和声明的下游接口；Syringe 补丁安装、自定义 PoweredBy 和完整激活内部未认证。`sparkle_refresh` 在未变/已变命中之前执行指针到期，并区分显式、Type 和 General 闪光来源。Rust 供电中心交错回归通过 `powered_center_edge` 和共享 Reactivate 所有者，而不是仅 EMP 的准入助手。现有 [`mcv_deploy_oracle`](../../tools/mcv_deploy_oracle.py) 还用实际 Unit EMP 虚拟和 7393C0 调用者准入边界执行整个 700D50。其原始任务/回合/站点控件保持不变。`ares_emp_mcv_shared_admission_and_pending_unload_respect_emp` 消费实时准入输出，并在 EMP 命中后通过真实对象 AI 驱动一次已开始的人类卸载。原生调用者接受的路径在移动和放置之前停下，因此语料库不认证完整转换或其时序。

通用 `ares_emp_sparkle_roots_bind_physical_bounds_before_anim_construction` 回归使用生产保留的 Rules/ART 读取、现有宽松资产绑定器和真实 Anim 构造函数。它覆盖全部三个名称来源和默认关闭时的缺失，无需仅测试用的帧数注入；合成 SHP 头建立元数据绑定，而不是解码像素或渲染同位。其最初的读取器检查消费 `registered_animation_readers`：实际构造函数 427530 在 Ares 读取器/Find 解析通用类型之前注册它们，且不再分配。Mod 专用的注册输入重放和运行时回执仍保密；公共语料库只含通用名称。导致这一依赖的运行时观察显示：EMP 状态循环成功，但没有 Anim 实例，并不是渲染器可见性缺陷。

额外的 `ai_mission_readers` 历史和 `ai_expiry` 控件执行安装的可空读取器和原始 QueueMission 主体。`ares_emp_ai_recovery_queue_matches_native_post_reactivate_controls` 回归只比较显式的 Reactivate 后服务边界，保留其计时器哨兵和全部三条 RNG 流。它不认证来自替代服务的 Reactivate 内部。单独的 `ares_emp_ai_drive_hit_and_actual_visits_queue_recovery_after_sparkle` 回归连接交付、两次真实对象 AI 访问、共享 Reactivate、闪光退场和仅排队的区域守卫恢复。这些 Rust 检查需要先执行，才能声称实现经过测试；渲染玩法比较仍单独进行。AI MCV 回归复用同一共享 MCV 场景，在正计数器期间执行自主 Hunt 访问，然后到期、排队 Hunt 和转换。没有使用 MCV 类别排除或第二次部署守卫。其任务处理器访问保留现有 Hunt 节奏的 RNG 抽取；新的准入比较本身不抽取任何东西，也不写计时器或 Detach。

同名全局任务/哈希回归位于 RuleSet 所有者内部。不同的物理层历史合理地具有不同的 `source_ini_hash` 值，即使最终文本相同。测试先检查这一区别，然后只规范化该私有测试输入，再检查保留的 Ares 状态：开启时有效哈希改变，关闭时保持相同。生产哈希和可见性不变。

名为 `ares_emp_` 的 Rust 回归消费这些原生输出，执行生产分层读取器和占用/坐标所有者，并覆盖命中、当前布局保存/加载、到期和指针清除。合成动画测试中的资产帧数是显式的夹具边界。实际渲染的单人游戏命中/到期比较是单独验证。

共享 INI 所有者保留原版 atof 现有的最近投影和显式 Ares `%lf` 截断模式。WinMain 的参数前 PC53/截断设置由 `tools/rules_oracle/read_double_percent.py` 固定；安装的 Ares 扫描器保留该模式。对有限十进制输入，Ares 模式用现有大整数依赖把最近的 binary64 量值与其精确十进制有理数比较，只在需要时向零调整一个 ULP。溢出仍为无穷，带符号零保留符号。该策略与原生读取器控件一致；任意长十进制/旧 CRT 中间双舍入仍未证实。它不实现第二套词法解析器，也不改变没有 Ares 的游戏的读取器。

持续时间数学使用现有确定性 PC53 算术/转换所有者。Ares CRT100772B0 把超出 i32 的值转换为 INT_MIN，不同于原版 qword/low32 转换。原生语料库包含软件调度和普通 SSE3 控件；Unicorn 错误的 SSE3 溢出结果已排除并记录。Range 比较长度平方，以避免平台 sqrt 差异；精确的零/半格和 XYZ 边界控件已固定，任意 FSQRT 舍入边界仍是小的未证实精度残留。

账本：EMP 交付/到期块不抽取 RNG，也不调用 DetachAll；复用的 Hunt 处理器保留现有节奏抽取，Anim 构造函数可以按作者设定的 RandomRate/bounce 设置抽取。计数器写入是交付/上限，加上每次实际 AI 访问的一次递减；Deactivate/Reactivate 保留现有任务/目的地计时器写入。Anim 到期写入 loop_remaining=0。建筑种类不增加自己的抽取或 DetachAll；它们的所有者保留各自的：Hover Robot Tank 的 Deactivate 抽取两次（Power_Off），移动中的已着陆 Aircraft 也一样（Fly 的 Power_Off，其 Stop_Moving 可能在 Find_Attack_Cell 中再次抽取），而工厂队列的挂起/恢复和 Super 的保持/释放会暂停并恢复其计时器。取消部署副本只写单位的计数器。

在通过地图叠放 EMP 炮、使用零售 Hills 规则的真实开火回归位于 [`emp_victim_tests.rs`](../../src/sim/game_entity/emp_victim_tests.rs)：一名行走的电脑步兵、三名矿工、一辆被尤里控制的坦克、一名坠落的伞兵、一辆 Hover APC 和一辆 Sea Scorpion、一枚在发射架上倾斜的 V3 火箭、一个 Spy Satellite Uplink，以及玩家的矿工和基地警告。[`emp_building_tests.rs`](../../src/sim/game_entity/emp_building_tests.rs) 在同一规则上增加建筑种类：坦克掩体中的坦克、建造场保留的生产、重新打包时被命中的建造场、Gap Generator、Psychic Sensor 的 Reveal、Robot Control Center、充能中的 Prism 支援者、带可驻防建筑和 Cloning Vats 的 Tesla Coil，以及没有电力的 LaserFencePost。

Delivery 的掩体测试（10062357..10062376）会放过 BunkerLinkedItem 为建筑（坦克掩体中的坦克）的受害者，除非弹头 PenetratesBunker；掩体本身是普通建筑受害者。

已着陆 Aircraft 的 Deactivate 到达 Fly 的 Power_Off override4CFD20：移动中的飞机会以 Random(20, 30) 向任一方向旋转（两次 Scenario 抽取）并停下；保持离线期间，Fly Process 会转动它（旋转步骤 4CE5A0；`Simulation::fly_power_off`、`fly_spin_step`）。

仍未解决：LaserFencePost 的栅栏段既不会被 DisableStuff 丢弃，也不会被 EnableStuff（4533A0）重建，因为 VERA 不建造任何栅栏（触发：EMP 命中 mod 的 post；效果：没有栅栏可丢；频率：带 LaserFencePost 类型的 mod）。Super 遍历仍只读提供者自己的类型，不读其升级的 SuperWeapon 键（`superweapon::provided_supers` 的现有残留）。原生 TypeImmune 扫描器索引 18/19 有合成 getter 证据，但其生产配置含义尚未确立；共享的 18 槽武器所有者未扩展。原生惰性默认免疫缓存由该链上等价的不可变 Type/类别决策表示，而不是持久化为第二个可变规则权威。原始活跃零售 TS EMP 生产者的可达性未经证实，本 Ares 扩展也未声称修复它。
