---
layout: default
title: "Ares 地面、机载和建筑电磁脉冲"
lang: zh-CN
---

# Ares 地面、机载和建筑电磁脉冲 <a id="ares-ground-airborne-and-building-emp"></a>

[English](../ares-emp.md) · **简体中文** · [Deutsch](../de/ares-emp.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会运行此链。其他游戏不使用扩展键或运行其 Bullet/AI 制作器。它涵盖了每一个足部受害者：驾驶、行走、悬停、船舶、传送、飞行、跳跃喷气机、火箭和隧道搬运工、人类或人工智能、团队内外、生成、奴隶或捕获管理者、持有的磁控管受害者或时空扭曲、收割机、坠落和精神控制的受害者，以及电磁脉冲阈值死亡。它承认每一个容易受到 EMP 影响的建筑：动力建筑、雷达和 SpySat 提供商、工厂和建筑工地、Gap 发电机、超级武器、PowersUnit、传感器、克隆、LaserFence、特斯拉充电、可驻防、取消部署和棱镜连接建筑。它拯救了坦克掩体中的一辆坦克，并宣布对玩家的矿工和基地进行攻击（announceAttack）。

## 建筑种类 <a id="building-kinds"></a>

IsTypeEMPProne（内联在 isEMPImmune10062D90 中）使 BuildingType 在使用正漏极、雷达、SuperWeapon/SuperWeapon2（已解析索引）、UndeploysInto、PowersUnit、传感器、LaserFencePost 或 GapGenerator 供电时容易出现问题； InvisibleInGame 从来都不是。明确的 `ImmuneToEMP=no` 使得任何其他类型都容易发生（战争工厂、克隆缸）。除了雷达/间谍卫星和 LaserFencePost 之外，交付或效果机构中没有任何内容测试建筑物的类型：每种结果都是 gamemd 的共享所有者对停用、禁用、不可操作的建筑物所做的事情，其房屋重新检查其技术树和电源。 VERA 到达这些业主：

- 工厂和施工场：Ares Deactivate1004CDC0 和 Activate1004CCB0（挂钩 70FC90/70FBE0）在转换时刷新建筑物的工厂队列（UpdateFactoryQueues10013250 -> Update_FactoriesQueues509140）。 Ares FindFactory10020D40 将已停用的工厂视为离线，因此当工厂处于 EMP 状态时，生产会暂停，而当工厂重新激活时，系统会保持解除状态。 UpdateConstructionOptions 的 hook4456E5 在众议院技术通行证中掉落了 EMPed 工厂的客串；放置和 Ares CanBuild 保留自己的答案（AtLimit，而不是 No）。当 IKnowWhatImDoing（A8E7AC，VERA 的对象放置范围）被提升时，两个钩子也会跳过激活声音。计算机工厂自己的产品（Factory_AI4500F0）读取没有停用并继续构建，就像在gamemd中一样。
- 间隙生成器：DisableStuff452480 消除命中时的间隙；下一个操作样本（43FB20 -> 4549B0）在到期后恢复它。
- 超级武器：Ares 用 GetSuperWeaponStatuses10038F10 取代了 House Super 通行证（钩子 50AF10、10039450；授予 10039580），其提供者仅由 HasPower 供电，没有 EMP 和操作员（10062F50），并且仅在未扭曲且既不是当前也不是排队的建造/销售时才充电。 IsPowered 类型在没有供电提供商（或低功率）的情况下保持，任何其他类型在没有充电提供商的情况下保持。库存通证永远不会持有非 IsPowered 的类型。
- PowersUnit：运行边缘失去房屋的动力中心（LostPoweredCenter50E0E0）并且机器人离线；到期后的边缘将他们带回来（50E010），并且Ares PoweredUnit100454F0拒绝EMP下的中心。
- 克隆槽：KickOutClones 的 lambda100112D0 会跳过非操作槽。
- 特斯拉线圈：Is_Operational4555D0 拒绝 EMP 建筑物，无论其充电器如何，并且共享火灾错误 (6FC2E0) 拒绝射击。
- 可驻防建筑物：居住者呆在里面；大楼的火灾也经历了同样的火灾错误。它们的点击臂是停用的光标链 ([ares-cloak-power.md](ares-cloak-power.md))。
- 取消部署：取消部署时建筑物被击中不会被停用（销售，10062D60）； Mission_Selling 的 hook44A04C (10053D60) 为单位提供建筑物的计数器及其闪光类型（当该类型不是默认类型 (10062F70）时），并且单位在下次 AI 访问时停用。
- Prism 塔：转发网络中的塔将其留在下一个操作样本（Ares10016950、hook454B3D），作为离线的塔。
- LaserFencePost：DisableEMPEffect100627F0 也可以在没有电源的情况下启用其 Stuff。两个 Stuff 主体调用的栅栏 recalc4533A0 没有 VERA 端口，因为 VERA 不构建任何栅栏部分。

UpdateSparkleAnim10062FD0 使用 ZAdjust -1024 绘制建筑物的闪光。

## 独立供电大楼 <a id="independent-powered-building"></a>

建筑路径使用相同的私有 `EmpState`、房屋和动画所有者。 Installed10062B40 弄脏了 House+1FC/+5778，通过原始 452480 禁用 Stuff，并在共享 Deactivate/ResetOrdersToGuard 中保留 Focus+218。 `BuildingOnline`+660 保持独立且不变。只有第一次激活才会执行这些 House/Stuff 转换并最初保存原始 LastMission；非零刷新和上限点击保留它们。现有的 4555D0 操作适配器现在读取共享 EMP 计数器，因此火灾准入、目标准入和通电插槽消费者会看到相同的值。现有的 Building GetFireError 和延迟火灾呼叫者仍然是消防当局。首次命中和延迟准入都使用现有的任务有效选择器5B3040：存在时为当前，否则排队。当前=-1 且已排队的 Construction18 的新 Unlimboed 建筑物保留该队列； LastMission 仍然记录原始电流，而不是有效任务。一旦延迟受害者的有效任务允许停用，AI tail 10053E1A..3E 就会保存原始电流并仅调用共享的停用。它不会重复房屋失效/DisableStuff或第一次命中的建筑焦点保存/恢复；因此，共享的眩晕清除了该延迟路径上的焦点。

Building43FE56 称为常见的 Techno AI。其类别branch6FABBC..C2仅跳过通用Stage前进（现有的UpdateAnimation4509DE所有者已经跳过它），然后到达flash6FAC31和尾部。结构调用者现在使用与脚相同的帖子所有者，取代了以前的手动闪光；它既不能第二次进入阶段，也不能闪烁两次。安装的Ares钩在同一到达点取代了原始 6FAF0D 的反尾翼，位于建筑物特定的加特林/维修/工厂尾翼之前。单独的原始柜台主体并不能建立活跃的零售正柜台生产者或库存错误。

Expiry100627F0 对 House 失效之前的运行状态进行采样。全功率使 Stuff 通过 452410 并重新激活，保持焦点。低功率到期会使 EMP 闪光消失，但会使 Stuff 禁用且 Techno 停用。恢复供电后，通过下一个建筑物操作边缘恢复保留的供电插槽；然后，实际的普通 Techno head1004B528..575 重新激活。后面的路径不会 EnableStuff 或保留 Focus：共享 Guard 重置会将其清除。结构缺乏在 100628B2 测试的脚标志，因此人工智能和人类建筑都没有排队地面单元狩猎恢复任务。

效果前坐标 100536E0/10053727 是扩展效果的局部坐标；原始伤害保留其自身的影响。它的 10053660 蹦床调用现有的平面 Distance_To5F6440 所有者，忽略 Z 并忽略目标建筑物的地基。严格距离<64 会重新读取目标 GetCoords+48，而不是 Building+A4 或 TargetCoordOffset。距离 API 现在可以从同一抽象 ID 空间解析源身份，包括 Bullet 的保留位置；所有六位前 Techno 源呼叫者仍然阅读他们原来的现场接收器。没有引入第二距离内核或坐标缓存。八个原始调用者切片控制 pin63/64、高 Z、基础折扣边界、非零目标偏移、缺失目标以及与子弹位置不同的传入影响。他们在效果生成器之前停下来，并没有建立完整的 AttachEffect/武器等效性。没有保留子弹的裸组件爆炸和共享虚拟单元路线保留了其明确的影响；它们剩余的指针/调用者行为在这个普通的实时父链之外（边界/临时目标频率未测量，可能存在局部效应中心差异）。

[native corpus](../tools/rules_oracle/ares_emp.json) 增加了四种免疫、三种基础/收集器、四种连接的建筑历史和一种有界暂停/定时器控制。历史记录执行原始的 Stun70F850、选定的建筑导航/目标设置器、AssignMission5B2FD0 和安装的激活挂钩，包括非空供电插槽 3。制作人提供的 House dirty 确认和任务输入更改仍然是明确的固定输入。它限制了这条无管理器路径上的 RNG/Detach 调用，而不是整个武器对等。 `ares_emp_building_native_admission_refresh_and_slot_lifecycle` 消耗这些控件，加上两个原始的有效获取器/延迟历史记录。这些使用实际的 Construction18，将当前 Move2 与排队的 Construction 进行对比，并比较已确认的 House 脏旗、原始 LastMission、已清除的 Focus、任务计时器、保留的供电插槽和未触及的 RNG。他们提供的队列更改仍然是显式输入，而不是完整的玩家放置回放。现有的生产 Unlimbo -> Enter_Idle_Mode44D6A0 队列所有者在 current=-1/queued Construction 出现的地方建立。母子弹/真实AI测试还连接了拒绝射击、低功率到期、下一头恢复和恢复塔射击；合成图像边界不是零售绘图比较。 Server Rust 检查和发布生产捕获是单独的验证步骤，而不是本机语料库声明。

Airburst 儿童风扇和 AttachEffect 仍然是独立的全武器残留。父`Airburst=yes`仍然进入现有的爆炸接收器一次，EMP在普通伤害和后来的原生Airburst尾部之前运行；没有童迷消费者并不能成为抑制父母EMP的理由。上述建筑类型由其各自的所有者涵盖，而不是由该连接的样本涵盖。负功率塔比较不包括正输出建筑物（包括明确的 ImmuneToEMP=无提供者和升级添加的输出）。他们的 EMP/产出核算和下游众议院效应仍未得到证实；频率未知，明确使用可能会暴露不正确的电源可用性。从该覆盖范围差距中无法推断出本机免疫/输出行为。

## 空降受害者和管理人员 <a id="airborne-victims-and-managers"></a>

Delivery10062320 负责第一个激活以启用EMPEffect10062B40。一架GetHeight大于0并且没有磁控管固定（脚+6AD）或掉落（+6AE）的飞机立即坠毁：计数器保持写入状态，63/62事件仍然开火，然后TechnoExt::Destroy10044300以开火者作为杀手和House杀死它（C4弹头，忽略防御）；无闪光或失活。每隔一次第一次命中都会保存 LastMission，让时间扭曲器走，释放磁控管所持有的物体，将一只脚从其团队中取出（LiberateMember（-1，false）），停用（重新选择选定的受害者），释放 CaptureManager 的受害者，使用发射器运行 ​​updateSpawnManager10063070 并暂停 SlaveManager 的 AI 计时器；这些是 PoweredBy 的 EnableEMPEffect2 也使用的共享所有者 (`sim::powered_by`)。在 EMP 下，updateSpawnManager 会销毁状态为 1..4 的单位的每个火箭节点 (+14)，并暂停 SpawnTimer 和 UpdateTimer； DisableEMPEffect100627F0（自然到期或治疗命中）在闪光和AI恢复之前恢复它们和从属计时器。在任何使计数器为正值的传递之后，当实时计数器超过 |Threshold| 时，内联 EMP.Threshold (TechnoTypeExt+13C) 就会摧毁受害者：始终为正值，默认为 -1，仅在 IsInAir 时，没有降落伞，不会坠毁，并且对于英尺而言，不会被磁控管抓住或掉落。因此，默认情况下，空中跳跃式喷气机命中超过一帧就会死亡，并在 EMP.Threshold=0 的情况下在空中保持停用状态。回归`ares_emp_flying_aircraft_crash_and_airborne_jumpjet_threshold` 和`ares_emp_spawner_loses_flying_rockets_and_holds_timers_until_expiry` 涵盖了两条路径。已着陆的 AI 飞机或跳跃式喷气机的地面回收与 AI Drive 的排队 EMPAIRecoverMission/Hunt 相同。

## 每个搬运工、矿工、坠落和受控制的受害者 <a id="every-mover-miners-falling-and-controlled-victims"></a>

Delivery10062320 没有测试移动器，因此 Rust 入场也没有测试。每个承认的移动者仅到达共享所有者：Deactivate的Power_Off（Hover的override516BF0将其旋转并解决；Fly的4CFD20旋转移动的着陆飞机），TechnoClass_Update1004B320的Ares停用单位停止，Teleport的停用MoveTo refusal1005D3E0，以及飞行的飞机，V3或Dreadnought火箭其中包括enableEMPEffect10062B40的崩溃。下落的物体不断下落，因为ObjectAI5F3F11测试没有失活，并且离线着陆；它的座舱盖使其免受阈值空中臂的影响。受精神控制的受害者会保留其控制者；它的所有者是控制者的房子，因此计算机控制者的受害者可以通过亨特恢复。隧道移动器保留基本 Power_Off 和不测试电源的进程 (0x728E30)。 Deactivate 的 ResetOrdersToGuard (0x70F850) 清除其目的地（vt+0x480，值为 null，单位设置器 0x741970），到达其 Stop_Moving (0x728C00)：一次挖掘变为 DugOut，一次下沉变为 PreDigOut，因此它结束了表面上的挖掘。单元格下方的一个不在单元格列表中（标记向上）且低于高度 0，因此两个聚集通道均未到达它。

EMP 下的收割机不抽取矿石收集叠加层：UnitClass_Draw_OreGatherAnim（Ares.dll `10053E50`，钩 `0x0073D219`）将 IsUnderEMP (vt+0x37C) 添加到叠加抽取之前的库存拒绝（`app::presentation::instances::units` 中的 `harvest_overlay`）。

DisableEMPEffect100627F0的Foot尾部（100628B2..10062972）是一个所有者`recover_ares_emp_foot_mission`，PoweredBy的DisableEMPEffect2 10062650用Hunt调用它：无人驾驶的Foot排队并启动Harmless；单位收割机（类型+E0E）或资源收集者（+5EC），人或计算机，排队并启动其保存的TechnoExt+14 LastMission，输入保存的守卫（100628DF..10062911）；任何其他没有人类控制的房子的脚下都会排队恢复任务未开始。战争矿工、时空矿工和奴隶矿工占据矿工分支；在此之前，奴隶矿工拿走了计算机狩猎。

雷达或 SpySat 提供商遵循独立构建路径。对于雷达 (+16A4) 或 SpySat (+16A5) 类型，两个效应体都脏了 RecheckRadar (House+5779)，启用 at10062B73..10062B91 并禁用 at10062840..1006285E，无论功率如何，House 雷达和 SpySat 扫描（Ares10024550/10024620，挂钩 508EBC/508F91）跳过 EMP 提供者。雷达类型无需耗电即可使用（IsTypeEMPProne 内联于 10062D90）。

## 宣布攻击 <a id="announceattack"></a>

enableEMPEffect10062B40 以announceAttack10062150 结束。 Native 首先测试 Owner == PlayerPtr (10062162); Rust 测试所有者是否是人类 House，因为 House Tags NotifyUnderAttack 引发的状态是每个同行共享的状态，并且该应用程序仅为本地所有者播放雷达事件和 EVA。对于几个人来说，本机仅在受害者的客户端上引发这些标签，这是故意不复制的。收集器建筑（Type+5EC）和单位收割机或收集器在 GetMapCoords41BEA0 和 `EVA_OreMinerUnderAttack` (100621F9..1006222C) 处获取 CreateRadarEvent(4)，没有警报器、盟友线或标签。另一栋既不是 Insignificant (+232) 也不是 BaseNormal=no (+154F) 的建筑物为 PlayerPtr (100621B3..100621CB) 获取 NotifyUnderAttack4F93E0：基本提示、警报器和 House Tag 事件 6，但没有盟友线，因为只有所有者的客户端才会调用它； 1x1 取消部署程序立即返回 (4F93EB..4F93FB)。恶意钩子10053980读取全局唯一的ReceiveDamage集(100536A0)，因此播放自己的线路。一架坠毁的飞行飞机在公告发布前返回。 `UnderAttackLine` 记录哪个调用引发了警告；现有的伤害和时间生产者保留他们的。

## 投入和国家所有权 <a id="input-and-state-ownership"></a>

`RulesPassProcessor` 跨 RULESMD、可选 LANGRULE、选定模式和场景读取保留每个达到的 TechnoType/Warhead 扩展，然后将其投影到相应的不可变 `ObjectType`/`WarheadType` 中。缺少的部分会跳过通行证。 `ini_value` 拥有共享的 Ares 整数、binary64/percent、可为 null 的 bool 和 int-or-bool 阈值读取器。构造函数默认值为 Duration=0、Cap=-1、Modifier=1、Threshold=-1、未设置 ImmuneToEMP 和未设置可为 null 的 Type Sparkle。老兵和精英 EMPIMMUNE 标志在空读取时独立保留，并在非空逗号分隔读取时替换其自己的层。

`EMP.Sparkles` 查找现有的没有分配的 AnimType。未知或空值保留先前的绑定；明确没有人清除它。实际选择的是 Warhead Sparkle，然后是可为空的 Type 覆盖，然后保留`[General]EMPulseSparkles`。显式 null 类型覆盖会阻止回退。 General 指针使用现有的RulesClass 指针读取器/保持器。同样保留的弹头、类型和通用名称仅在游戏中以Ares方式读取时输入`effect_asset_catalog::anim_class_roots`。应用程序现有的宽容 SHP 绑定器在动画构建之前提供其物理帧边界；它的调度程序绑定集还提供渲染器的效果图集根。仅按名称存在的 ART 元数据不提供这些界限。这是新Ares生产者必需的依赖项，而不是关于主动零售 EMP 路径的声明。

现有的全局`AresGlobalControls` 所有者保留可为空的`[CombatDamage]EMPAIRecoverMission`。构造函数1002A360初始化其value0和present=false。无条件 before-Type-data reader679A15 ->1002B356 ->1002AB60/1002AECF 使用 ReadString2048 和现有的命名 Mission 查找 5B3910。缺失值、空值和无效值通过 RULESMD、LANGRULE、模式和场景传递保留先前的选择；命名值设置它。数字字符串和`none`不是任务别名。此读取不同于早期的进程进入阶段门控全局控制读取。新规则构造/重置清除可为空设置；同一所有者提供规则兼容性哈希。

`GameEntity::EmpState` 私人拥有 Techno+504，所持有的 Anim 引用和 LastMission（构造函数 -1）。现有的Deactivation拥有共享的离线锁存器、运动电源和ResetOrdersToGuard；动画的构造、所有权和退出仍保留在 AnimClass 中。 `EntityStore::hold_emp_sparkle` 将闪光存储在其持有者上并更新动画持有者索引。 AnimPointerExpired 清除匹配的引用。 Limbo 不会清除或推进计数器。销毁使用现有对象/附加动画生命周期，无需发明 EMP 析构函数。

## 关联行为 <a id="connected-behavior"></a>

安装的 Ares Bullet46920B ->100536E0/10052870 在辐射之后和专有的特殊/普通损坏（包括损坏=0）之前运行。地面收集使用现有的 CellClass 占用和虚拟 GetCoords 所有者、安装的 10035AC0 光标、完整 XYZ 截止和签名的本机 UniqueID 设置顺序/重复数据删除。它不会扫描每个影响的每个世界实体。

Delivery10062320 应用源导向联盟/可空所有者过滤、主动铁幕、扭曲、类型/等级免疫和本机绝对值 (verses)<0.001 门。诗篇是入学测试，而不是持续时间量表。只有正持续时间才使用类型修饰符；本机有符号整型转换和上限控制保留的计数器。第一个活动转换会保留选择，在当前任务允许时调用现有的“停用”，并最多创建一个附加闪光。重复的上限命中不会重复停用或构造函数工作。 cap 分支在原始最小/最大顺序内保持带符号的包装加法：正溢出不能虚假地清除已经较长的效果，并且带有 cap0 的非正增量会清除它。当刷新改变活动计数器时，只有明确的弹头闪光才能构建替换。类型/一般后备属于首次激活；刷新时过期的回退仍然不存在。

同一交付拥有附加对象 EMP 触发事件。第一次激活时，它会升高 63（在 EMP 下），然后升高 62（在 EMP 下）；清除计数器的治疗命中首先会运行现有的禁用所有者，然后提高 65（由 House 移除的 EMP），然后是 64（移除的 EMP）。自然倒计时到期不会引发任何删除事件。每次引发都会解析当前标签，并且调用者在通用事件之前重新读取 Alive，以便同步死亡或标签分离生效。现有标签/触发器所有者评估这些偶然的非持久事件：受影响的 Techno 和引发的类型必须匹配，当前计数器对于 62/63 必须为正，对于 64/65 必须为非正，并且 63/65 另外将源的原始 House 数组索引与事件参数进行比较。他们既不使用国家/地区查找，也不使用 Player@X 转换。原生通用 Sparkle 尾部在标签回调后仍然运行；它查询实时计数器并保持动画。原始Ares3.0指令：delivery100624C5..10062563、Tag Tampoline10025FA0 -> gamemd6E53A0、predicate1004F7DC..1004F870、flags1004F6A0和persistence1004F610。正式版本的Ares.dll.inj安装谓词at71E949并交付at46920B。这些是独立读取的控制流结果，具有源过滤的生产回归、事件对、回调死亡/分离和自然过期排除。

实际的 Techno AI tail6FAF0D ->10053DF0 每个访问的对象都会递减一次。有效的卸载、施工和销售推迟停用。稍后的普通任务可以停用，而不会恢复选择或重复第一次命中建筑物的副作用。当供电许可时，到期将调用现有的重新激活/防护行为；它不会恢复旧的人类移动或攻击顺序。它结束所保留的动画的剩余循环并释放引用，而不是硬删除动画。控制、火灾错误和隐身消费者读取相同的计数器。运行时校验和和当前布局快照包括其状态；规则兼容性包括有效的扩展字段。此更改不保证旧的二进制保存布局兼容性。

在该到期前缀之后，安装的disable100627F0的1006293A块使用现有的ControlledByHuman50B730决策。普通 AI Drive 受害者通过现有的 QueueMission5B35E0 所有者（强制为 false）对配置的恢复任务或未设置的 Hunt15 进行排队。它不会开始、恢复保存的旧顺序、重置计时器或抽取 RNG。同当前保护队列保留原始队列/旁路保护。战役 PlayerControl 算作人类；在非战役模式下，只有 IsHuman 标志可以。人类受害者会跳过这个区块。

该功能还通过Activate1004CCB0 的准入扩展了现有的共享`techno_reactivate` 所有者。选定的普通实时行驶/步行路径否决，而 Techno70EFD0 报告正 EMP； PoweredUnit100454F0 另外需要在现有房屋建筑命令中匹配计数的 PowersUnit 建筑，而无需 EMP。该门可在命令、运动或声音更改之前保护电源中心恢复呼叫者以及电磁脉冲到期。 EMP 调用者不再重复较弱的聚合计数检查。其他游戏保留原来的 70FBE0 行为。 Unit746C90 的独立 DeathFrame 覆盖和自定义 PoweredBy/其他扩展依赖项位于这个普通的活体受害者链之外。

现有单元 `can_deploy_slash_unload` 所有者应用正 EMP 虚拟 veto700E47..700E53（实时 Unit746C90 ->70EFD0）。在 MCV 转换可以丢弃 EMP 受害者之前，这可以通过同一 Deploy7393CC 调用者保护已经开始的人工卸载和自主 AI 部署。其他游戏保留其现有的构造函数零路径；主动零售 EMP 生产者的可达性不是从这个共享的本地消费者推断出来的。单独的 DeathFrame 虚拟覆盖仍然在普通的实时地面链之外。

一个 EMP `Deployer=` 步兵在其 What_Action 的开头回答 NoDeploy（InfantryClass_GetActionOnObject_EMP 10053DB0，钩子 `0x51E3B0`），无论在线与否，并且在 Deactivated 钩子（`0x51E440`）之前：`ares_emp_deployer_refuses_itself` 给出光标，因为没有到达 Ares `Cursor.*` 钩子，所以单击调度它（`ares_head_hook_selection_click`），因此click 不向他排序任何内容并保留选择。部署键询问 CanDeploySlashUnload，而不是 What_Action。

## 可重复的证据和界限 <a id="reproducible-evidence-and-bounds"></a>

安装的 DLL SHA256 由制作者和语料库固定。确切的条目、未触及的代码保护、传输替换和重放命令位于[`ares_emp.meta.json`](../tools/rules_oracle/ares_emp.meta.json) 中。输入的可执行身份和重放收据被私下保留；可执行字节未分配。现有的 [`ares_emp.py`](../tools/rules_oracle/ares_emp.py) 生产者在 [`ares_emp.json`](../tools/rules_oracle/ares_emp.json) 中记录本机读取器、上限、交付、收集器、AI、火花和指针到期执行。原始的 Deactivate、Reactivate 和 Anim 构造函数内部声明为该工具中的下游服务边界，未通过其连接的示例进行认证。 Rust 链调用其现有所有者，而不是重复这些实现。 `activation` 控件还执行已安装的激活导出和实际的单元/建筑物 EMP 虚拟叶，以及其 PoweredUnit 建筑物扫描。他们使用显式的普通DeathFrame=-1并声明下游接口；注射器补丁安装、定制 PoweredBy 和完整激活内部结构未经认证。 `sparkle_refresh` 在未更改/更改的命中之前执行指针到期，并区分显式、类型和一般闪光来源。 Rust 电源中心交错回归通过 `powered_center_edge` 和共享的 Reactivate 所有者，而不是仅 EMP 的准入助手。现有的 [`mcv_deploy_oracle`](../tools/mcv_deploy_oracle.py) 还使用实际的 EMP 虚拟单元和 7393C0 呼叫者准入边界执行整个 700D50。其原始任务/回合/站点控制保持不变。 `ares_emp_mcv_shared_admission_and_pending_unload_respect_emp` 消耗实时准入输出，并在 EMP 命中后通过真实对象 AI 驱动开始人类卸载。本地调用者接受的路径在移动和放置之前停止，因此语料库不证明完全转换或其时间安排。通用`ares_emp_sparkle_roots_bind_physical_bounds_before_anim_construction`回归使用生产保留的规则/ART读取、现有的松散资产绑定器和真实的Anim构造函数。它涵盖了所有三个名称源以及默认关闭的缺失，无需仅测试帧计数注入；合成 SHP 标头建立元数据绑定，而不是解码像素或渲染奇偶校验。它的初始读取器检查消耗`registered_animation_readers`：实际的构造函数427530在Ares读取器/查找解析泛型类型之前注册泛型类型而无需进一步分配。 Mod 特定的注册输入重放和运行时收据保持私密；公共语料库仅包含通用名称。导致这种依赖性的运行时观察显示，EMP 状态循环成功，没有 Anim 实例，而不是渲染器可见性缺陷。

附加的 `ai_mission_readers` 历史记录和 `ai_expiry` 控件执行已安装的可空读取器和原始 QueueMission 主体。 `ares_emp_ai_recovery_queue_matches_native_post_reactivate_controls` 回归仅比较显式的重新激活后服务边界，保留其计时器标记和所有三个 RNG 流。它不证明从替代服务重新激活内部。一个单独的 `ares_emp_ai_drive_hit_and_actual_visits_queue_recovery_after_sparkle` 回归连接交付、两次真实对象 AI 访问、共享重新激活、火花退役和仅排队的区域警卫恢复。这些 Rust 检查需要在声明经过测试的实现之前执行；渲染的游戏玩法比较仍然是分开的。 AI MCV 回归重用相同的共享 MCV 场景，在正计数器期间执行自主 Hunt 访问，然后到期、排队 Hunt 和转换。不使用 MCV 类别排除或第二部署防护。它的任务处理者访问保留了现有的亨特节奏 RNG 抽签；新的准入比较本身不绘制任何内容，也不执行计时器或分离写入。

同名的全局任务/哈希回归位于规则集所有者内部。不同的物理层历史合理地具有不同的 `source_ini_hash` 值，即使最终文本相同。测试首先检查该区别，然后仅对私有测试输入进行规范化，然后检查保留的 Ares 状态，更改有效哈希值 ON 并将其保留为 OFF。生产散列和可见性保持不变。

名为 `ares_emp_` 的 Rust 回归使用这些本机输出，执行生产分层读取器和占用/坐标所有者，并覆盖命中、当前布局保存/加载、过期和指针清除。合成动画测试中的资源帧数是一个明确的固定边界。实际渲染的单人游戏点击/过期比较是单独验证的。

共享 INI 所有者保留 atof 现有的最近投影和显式 Ares `%lf` 切割模式。 WinMain 的预参数 PC53/chop 设置由 `tools/rules_oracle/read_double_percent.py` 固定；安装的Ares扫描仪保留该模式。对于有限十进制输入，Ares 模式使用现有的大整数依赖性将最接近的二进制 64 位值与其精确的十进制有理数进行比较，仅在需要时将一个 ULP 调整为零。溢出仍然无穷大，带符号的零保留其符号。此策略与本机阅读器控件相匹配；任意长十进制/传统 CRT 中间双舍入仍未得到证实。它不会实现第二个词法解析器，也不会改变没有 Ares 的游戏的读者。

持续时间数学使用现有的确定性 PC53 算术/转换所有者。 Ares CRT100772B0 将 i32 外的值转换为 INT_MIN，这与库存 qword/low32 转换不同。原生语料库包括软件调度和普通的SSE3控件； Unicorn 不正确的 SSE3 溢出结果已被排除并记录。 Range比较长度平方以避免平台sqrt差异；精确的零/半单元和 XYZ 边界控制被固定，而任意 FSQRT 舍入边界仍然是一个小的未经验证的精度残差。

Ledger：EMP 交付/到期区块不绘制 RNG，也不调用 DetachAll；重用的 Hunt 处理程序保留其现有的节奏绘制，并且 Anim 构造函数可以针对创作的 RandomRate/bounce 设置进行绘制。计数器写入是每次实际 AI 访问的交付/上限和一次减量；停用/重新激活保留其现有的任务/目的地计时器写入。动画到期写入loop_remaining=0。建筑类型不添加自己的绘图或 DetachAll；它们的所有者保留自己的：悬停机器人坦克的停用绘制两次（Power_Off），移动的着陆飞机的停用绘制两次（Fly的Power_Off，其Stop_Moving可能会在Find_Attack_Cell中再次绘制），以及工厂队列的暂停/恢复和超级的保持/释放暂停并恢复其计时器。取消部署的副本仅写入该单元的计数器。

零售山规则的真实火力回归，在地图上分层放置 EMP 枪，在 [`emp_victim_tests.rs`](../src/sim/game_entity/emp_victim_tests.rs) 中：一名行走的计算机步兵、三名矿工、一辆尤里控制的坦克、一名坠落的伞兵、一辆悬停 APC 和一辆海蝎、一枚在发射器上倾斜的 V3 火箭、一个间谍卫星上行链路，以及玩家的矿工和基地警告。 [`emp_building_tests.rs`](../src/sim/game_entity/emp_building_tests.rs)按照相同的规则添加了建筑类型：坦克掩体中的坦克、建筑场的保留生产、重新包装时的院子撞击、间隙发生器、心灵传感器的揭示、机器人控制中心、棱镜支持者中间充电、带有驻防建筑和克隆桶的特斯拉线圈以及没有电源的激光栅栏柱。

Delivery 的掩体测试 (10062357..10062376) 可以保护 BunkerLinkedItem 为建筑物、坦克掩体中的坦克的受害者，除非弹头穿透掩体；地堡本身就是一个普通建筑的受害者。

着陆飞机的 Deactivate 达到 Fly 的 Power_Off override4CFD20：移动的飞机以 Random(20, 30) 任一方式旋转（两个场景绘制）并停止，Fly Process 在其保持离线状态时将其转动（旋转步骤4CE5A0；`Simulation::fly_power_off`、`fly_spin_step`）。

仍然打开：LaserFencePost 的栅栏部分既不会被 DisableStuff 丢弃，也不会被 EnableStuff (4533A0) 重建，因为 VERA 不会构建任何内容（触发：EMP 击中 mod 的帖子；效果：没有栅栏可掉落；频率：具有 LaserFencePost 类型的 mod）。超级通行证仍然只读取提供者自己的类型，而不是其升级的超级武器密钥（`superweapon::provided_supers` 的现有残留）。原生类型免疫扫描仪索引18/19具有合成吸气剂证据，但其生产配置含义尚未建立；共享18槽武器拥有者未扩展。本机惰性默认免疫缓存由该链上等效的不可变类型/类别决策表示，而不是作为第二个可变规则权限持久保存。原始主动零售 TS EMP 生产者的可达性未经证实，并且未声称此 Ares 扩展已修复。
