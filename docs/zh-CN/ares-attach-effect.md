---
layout: default
title: "Ares 内置 AttachEffect"
lang: zh-CN
---

# Ares 内置 AttachEffect <a id="ares-builtin-attacheffect"></a>

[English](../ares-attach-effect.md) · **简体中文** · [Deutsch](../de/ares-attach-effect.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个构建都会运行普通的地面受害者和类型拥有的自身效果，具有有序的脚步速度、技术火力/装甲/ROF 和临时隐形能力。没有Ares的游戏就没有附件向量、更新、伤害预效或动画根。快照包含自动快照布局摘要中的新状态；旧的布局被拒绝。

## 所有者和命令 <a id="owners-and-order"></a>

保留的规则注册表拥有`AresWarheadRules`：EMP 和 AttachEffect 共享现有的 House 准入功能，而不是维护单独的副本。 WarheadExt 构造函数 `10051890` 提供默认值。读取器 `10058A50` 通过现有的 Ares 标量读取器和注册的 AnimType 查找按本机顺序读取 15 个 AttachEffect 键。丢失和无效的密钥保留实时值。 `AttachEffect.Damage`、`AttachEffect.DamageDelay` 和 `AttachEffect.Warhead`（`Misc/AttachEffect.cpp` 的残余损伤概念）在源代码中被注释掉，`10058A50` 中不存在；安装的 Ares 无法读取它们，因此随着时间的推移，附加效果不会造成任何伤害，并且 VERA 无法读取任何密钥。 `RuleSet` 项目配置；它的动画在模拟构建之前进入现有的资产闭合和物理框架绑定。

`GameEntity::attach_effects` 拥有对应于 TechnoExt+20 的有序实例和隐藏动画标志。每个实例都保留其描述符标识（弹头或类别限定的技术类型）、动画、剩余持续时间和第一个源房屋。它被保存并散列。其他地方没有额外的计时器、效果列表或指针注册表。

安装的子弹钩 `46920B -> 100536E0` 在 EMP 回调之前捕获现场射击者的房屋，然后在 EMP 之后和普通伤害（包括零伤害命中）之前调用 AttachEffect `10052700`。两种效果均调用同一个收集器 `10076660` 端口（单元列表加上空中 FootClass 通道）。 House、健康、live/limbo、绝对诗句和原生铁幕计时器决定入场； EMP 免疫不会拒绝 AttachEffect。

附加`10058520`重置非累积持续时间而不替换其第一个源房屋。公共头 `1004B434 -> 10058E00` 在正持续时间递减之前、延迟 EMP 恢复 `1004B528` 之前处理动画可见性。 Limbo、传送器和超时空传送仪的 +27C 闩锁跳过整个访问。负持续时间不会减少。零使实例过期。

动画创建`100586E0`使用现有的Anim构造函数、标志`600`、SetOwnerObject、循环byte255和保留的源House。动画指针到期接收器 `10046F20 -> 10058770` 仅清除所保留的引用。丢失的指针不会独立重生；隐藏到可见的转换可以。替换动画时，Create 在旧的 UnInit 之前发布新引用，然后设置owner/iterations/House。其早期的可见性门保留了旧的动画。 Reapply 不会在调用 Create 之前清除它。现有的到期索引源自附件所有者的引用。

删除 `6F6AC9 -> 1004B140 -> 100588E0` 会破坏保留的动画并仅针对非空向量设置隐藏标志。默认效果保持暂停状态；那些带有 DiscardOnEntry 的被删除。技术析构函数 `6F4500 -> 10046FA0 -> 10042C30` 会销毁库存语音尾部之前的剩余动画。两者都重用现有的 Anim UnInit/expiry/sound/deferred-deletion 所有者。

## 附着速度 <a id="attached-speed"></a>

`GameEntity::recompute_ares_attached_stats`拥有原生`100460A0`的速度臂。它读取相同的有序实例向量。 `FootSpeedState` 将永久板条箱基线 (Ares TechnoExt+90) 与派生的 Foot+580 输出分开；只有它的方法才写那些私有字段。派生的缓存被保存并散列，并且规则绑定的快照恢复拒绝与其基线和保留效果不一致的缓存。自动布局摘要覆盖缓存。

新附件在动画构建后聚合 (`1005869F`)。公共更新会在一次重新计算之前压缩所有过期实例 (`10058F79`)，并且仅当 DiscardOnEntry 删除实例时才会删除聚合 (`1004B197`)。 speed-crate 接收者 (`1005FA00`) 承认永久基线，写入它，然后重新计算。刷新、指针过期、可见性更改和销毁不会发明聚合写入。

该功能还保留了已安装的 Ares 的速度板条级门：Speed1 在测试永久基线后直接进入 481D52，绕过库存飞机排除。 Speed2 拒绝 WhatAmI3，原始 vtable 将其识别为 AircraftType，而不是 Aircraft2。因此，受支持的地面显示步兵演员（Unit1、Aircraft2 和 Infantry15）共享 Ares 基线准入。没有Ares的游戏保留了最初的飞机排除项。一个小型生产等级/基线表检查这两个配置文件；此准入检查不会得出飞机飞行速度或自然板条箱可达性等价性。

现有的`current_type_speed`/Foot getter消耗其原始House、截断、FASTER和速度分数顺序中的有效乘数。驾驶/运输、步行、悬停、运动准备和目标领先已经共享该吸气剂；没有人再次乘以 AttachEffect。通过现有的确定性算术所有者，折叠保留本机有序 x87 状态，直到进行二进制 64 存储为止。当前的 Rust Fly、Jumpjet 和 Rocket 运动不读取此 Foot getter。他们的附加速度消费者行为仍未得到该 Drive 链的证实；来源观察并不能证明本地人不需要这种支持。

[Four native speed histories](../tools/rules_oracle/ares_attach_speed.json) 覆盖刷新/过期、先前的速度箱子、减速时箱子拾取，然后重复拒绝和DiscardOnEntry，以及与中性附件共存。他们的[producer](../tools/rules_oracle/ares_attach_speed.py) 重用现有的本机探针并执行真正的读取器、聚合、板条箱挂钩和常见的 Foot getter。这些历史是与六部保留的中立历史分开执行的；断言输出投影不会重新运行或从 Rust 派生数字黄金。 [Metadata](../tools/rules_oracle/ares_attach_speed.meta.json) 记录本地身份和提供的世界边界。

在那些有界控件中，文本`0.2`存储`3FC9999999999999`；原始速度 10 变为 1，而不是 2。 prior1.2 crate 会降低速度2并在到期时恢复11。 Drive Process 和父 Bullet 是 Rust 生产集成检查，而不是本机移动距离黄金。父级 Airburst 爆炸先于其后来的子级风扇达到共享的预效果。未实现的Airburst风扇仍然是一个单独的射弹残留物；该链不制造它。

## 附属火力 <a id="attached-firepower"></a>

同一个 `100460A0` 所有者现在从永久 firepower-crate 基线 (Ext+80) 折叠 FirepowerMultiplier。每个有序条目都会在`10046180`处溢出binary64；这与 Foot 速度累加器保留的 x87 堆栈不同。 `CrateMultipliers` 私人拥有该基线和承诺的 Techno+160 输出。选择器和重复收件人检查读取基线，而现有的 FireAt 和 EstimateDamage 查询读取有效输出。 House 和 FIREPOWER 等级乘数仍保持其现有的下游顺序。没有第二个每次射击/目标扫描乘数或效果列表。

接受的 crate 接收者会在其回调和下一个接收者之前立即重新计算，就像`1005F997..1005F99D` 所做的那样。 Ares Firepower1 在基线测试后绕过了库存 Is_Armed 排除；没有Ares的游戏会保留这种排除。刷新、指针过期、可见性和销毁保留现有的非聚合边界。过期和实际丢弃清除通过同一所有者所使用的速度重新计算一次。

[Two native histories](../tools/rules_oracle/ares_attach_firepower.json)，它们的[producer](../tools/rules_oracle/ares_attach_firepower.py)和[metadata](../tools/rules_oracle/ares_attach_firepower.meta.json)涵盖了非身份读取器、效果之前/期间的板条箱、重复拒绝、刷新、到期、有序累积因子、丢弃、房屋/排名阶段和负伤害旁路。原生 FireAt 伤害片段和完整估计器读取原生聚合写入的相同 actor+160；没有注入预期因子。本机覆盖范围不包括整个 FireAt、Bullet/health 提交和扫描调度程序。单独的 Rust 生产集成遵循真正的父项目符号，包括效果、下一次射击/HP、共享扫描借记和恢复。两项指定的火力测试均在支持 R25 Ares 的集成运行中通过。该批次在 7 项不相关的固定装置检查中退出 101；优化后的生产验收仍有待确定。

保存保留私有可选的派生火力值，并在恢复之前根据永久基线和规范有序条目对其进行验证。没有 Ares 的游戏会保留其哈希流；不同的有效值和基线值会添加仅限 Ares 的哈希记录。待删除参与者保留本机 DTOR 的不重新计算行为。

## 证据和限制 <a id="evidence-and-limits"></a>

[Native controls](../tools/rules_oracle/ares_attach_effect.json) 和它们的 [reproducible harness](../tools/rules_oracle/ares_attach_effect.py) 执行六个历史记录：使用另一个源重复命中、外部动画指针到期、删除/unlimbo/析构函数、DiscardOnEntry、取消隐藏之前的新命中以及跨斗篷过渡的动画重置。最后两个作为一个增量批次执行，无需回放原始四个批次。 [metadata](../tools/rules_oracle/ares_attach_effect.meta.json) 固定Ares身份、执行入口点和明确的世界服务边界。动画内部 RNG、渲染、构造函数和 Detach 级联在此不是本机模拟的； Rust 集成分别锻炼了生产所有者。这些控制不支持整体模式或像素奇偶校验。

`ForceDecloak` 在新条目动画/聚合工作或非累积刷新后调用现有的 `CloakRuntime::start_uncloaking` 所有者。安装的 Ares `AttachEffectTypeClass::Attach` (`0x100586A4..0x100586C0`) 使用声音抑制参数集调用 Stock `StartUncloaking` (`0x007036C0`)。状态1/2进入解锁状态；状态 0/3 保留其时钟和进度。效果到期不会逆转该转变。没有引入额外的斗篷计时器或状态，并且没有Ares的游戏保留库存读取器/调度。

地面弹头装甲效果使用现有的板条箱倍增器所有者作为永久板条箱基线和有效装甲。 Ares`RecalculateStats`（`0x100460A0`，装甲环`0x10046192..0x10046199`）从Ext+88开始，乘以有序效果并发布Techno+158。现有零售 ReceiveDamage 和 EstimateDamage 消费者会读取该有效值。 Armor1/Armor2 板条箱挂钩 (`0x1005F840`/`0x1005F870`、[Ares Crates.cpp](https://github.com/Ares-Developers/Ares/blob/master/src/Misc/Crates.cpp)) 测试/写入基线，然后在下一个接收者之前重新计算。 Expiry 和 DiscardOnEntry 通过共享附件生命周期恢复基线。基线和有效装甲都会在恢复时保存、散列和验证；添加的保存字段仅限Ares。 Ares 不玩的游戏会保留其状态和哈希值。

当前链允许禁用 TemporalHidesAnim 的效果。时间隐藏行为和空中半距离收集仍然是后期机制，而不是默默的纯视觉效果。他们的活跃调用者保持更广泛的兼容性目标开放。共享收集器保留其记录的分数距离舍入残差。除了实际的正持续时间访问之外，没有添加明确的 RNG 抽签或计时器；现有的 Anim 构造函数拥有自己的 RNG，同步 UnInit 拥有分离/到期工作。手动游戏接受仍有待确定。

## 自身效果和临时隐形能力 <a id="self-effects-and-temporary-cloakability"></a>

TechnoTypeExt的嵌入式描述符（构造函数`0x1003CA84`）使用相同的`ReadINI`阅读器（`0x10058A50`，调用者`0x1003E8D4`）作为弹头。保留的图层、默认值和注册的动画查找使用现有的规则所有者。 `Cloakable.Allowed` 默认为 true（`0x1003C9D7`，阅读`0x1003EBEF`）。

现有附件所有者存储初始/重复等待、已应用或禁用状态。安装的分配 `0x10042CD7` 用 INT_MAX 播种等待；更新 `0x10058F82..0x10058FE7` 在首次使用时替换 InitialDelay。实际演员访问的积极等待减少；零次尝试共享 Attach 所有者，负等待仍待处理。 《地狱边境》、乘客和计时锁暂停了整个更新。停用会使当前类型拥有的条目过期，并且过期会在同一访问的挂起状态处理之前安装延迟。使用 DiscardOnEntry 进行删除不会重置已应用的状态 (`0x100588E0`)。

RecalculateStats (`0x100460A0`, cloak OR at `0x1004617D`) 将来自规范效应向量的临时隐形性投影到现有的隐形所有者中。它保留了永久的板条箱补助； Cloak1 (`0x1005F8D0`) 单独检查类型/等级能力，即永久授予和 Cloakable.Allowed。到期使正常的隐身时钟在其非隐身转换过程中保持运行。序列化、散列和恢复一致性检查涵盖了等待和导出的能力。

现有的脚斗篷生产商消耗了这种能力。安装的ShouldNotCloak（`0x10043A40`）检查实际持有的降落伞动画、允许、停用、EMP、麻痹和计时状态。 CloakStop使用现有的Is_Moving查询（`0x10048250`）；正常计时器、战斗范围查询和斗篷转换保留其现有所有者。固有的自隐身不适用库存地面高度限制（`0x10043990`）。

这涵盖了非武装地面自我隐形路径。依赖于功率和仅部署的斗篷、自定义斗篷阶段/高度和声音覆盖、驱动程序丢失和 CloakSkipTimer 生成器、无源发电机高度准入以及构建斗篷 AI 仍然需要自己的链。使用这些机制的配置不会通过此更改建立为等效的。不增加新的RNG抽签；效果动画保留现有的构造函数并分离生命周期。

## 附上重装时间 <a id="attached-reload-time"></a>

同一附件所有者从共享描述符读取器（`0x10058AF4`，描述符+28）折叠`AttachEffect.ROFMultiplier`。安装的 Ares `TechnoExt::RecalculateStats` (`0x10046184..0x1004618B`) 从 1 开始，在每个有序因子后溢出 binary64，然后在 `0x10046130..0x10046134` 处提交 Ext+78。导出的值将被保存、散列并在恢复时根据规范条目进行检查。它使用现有的创建、到期和 DiscardOnEntry 重新计算边界，包括自身效果。

共享`TechnoClass::GetROF`端口在已安装的`TechnoClass_GetROF_AttachEffect`钩子（`0x10047A40`，原始站点`0x6FD0BF`）处消耗它：在加载武器ROF之后，在乘以House偏置并添加抖动之前。将其应用于最终的整数重新加载会产生不同的结果。建筑钩子（`0x10047A60`，站点`0x6FCFA4`）绕过了原来的Ammo>1返回。声波/活粒子和中爆发返回不会到达 ROF 钩。 FireAt、C4 和炮手切换都使用现有的快照/查询所有者。应用程序和到期永远不会重写已运行的重新配置计时器，以匹配 [Ares reload sampling rule](https://ares-developers.github.io/Ares-docs/new/attacheffect.html)。

两个重点回归涵盖四个执行的本机数字控制、没有 Ares 的库存结果/RNG，以及真正的 Bullet/FireAt/ObjectAI 到期加上保存/恢复链。不添加任何模组资产、本机工具或执行语料库。这不会实现单独记录的 MobileFire=no stop-rearm caller；选定的地面武器调用者使用 MobileFire 的默认值 yes。
