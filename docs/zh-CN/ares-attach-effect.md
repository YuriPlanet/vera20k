---
layout: default
title: "Ares 内置 AttachEffect"
lang: zh-CN
---

# Ares 内置 AttachEffect

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏按 Ares 运行时（[Ares](ares.md)），每个构建都会运行普通的地面受击目标效果与类型自有效果，按序叠加 Foot 速度、Techno 火力/装甲/装填速度与临时隐形能力。没有 Ares 的游戏既没有附着向量，也没有更新、伤害预效果或动画根。快照会把这份新状态纳入自动快照布局摘要；旧布局一律拒绝。

## 所有者与顺序

保留的规则注册表持有 `AresWarheadRules`：EMP 与 AttachEffect 共用现有的 House 准入函数，而不是各存一份副本。WarheadExt 构造函数 `10051890` 提供默认值。读取器 `10058A50` 按原生顺序、经现有的 Ares 标量读取器与已注册的 AnimType 查找，读取 15 个 AttachEffect 键。缺失或非法的键保留当前值。`AttachEffect.Damage`、`AttachEffect.DamageDelay` 与 `AttachEffect.Warhead`（`Misc/AttachEffect.cpp` 的残留伤害构想）在源码中被注释掉，`10058A50` 里也不存在；已安装的 Ares 从不读取它们，所以附着效果不会造成持续伤害，VERA 两个键都不读。`RuleSet` 投影这份配置；其动画在模拟构建之前进入现有的资产闭包与物理帧绑定。

`GameEntity::attach_effects` 持有有序实例与隐藏动画标志，对应 TechnoExt+20。每个实例保留描述符标识（弹头，或带类别限定的 TechnoType）、动画、剩余时长与首个来源阵营。它会存档并参与哈希。其他位置没有额外的计时器、效果列表或指针注册表。

已安装的 Bullet 钩 `46920B -> 100536E0` 在 EMP 回调之前捕获现场发射者的阵营，然后在 EMP 之后、普通伤害之前调用 AttachEffect `10052700`，零伤害命中同样如此。两种效果都调用同一个收集器 `10076660` 的移植（单元格列表加上空中 FootClass 遍历）。阵营、生命、存活/Limbo、绝对 Verses 与原生铁幕计时器决定准入；EMP 免疫不会拒绝 AttachEffect。

Attach `10058520` 重置非累积时长，但不替换其首个来源阵营。公共头部 `1004B434 -> 10058E00` 在递减正时长之前处理动画可见性，早于延迟的 EMP 恢复 `1004B528`。Limbo、运输载具与超时空传送仪的 +27C 锁存跳过整个访问。负时长不递减；零则让实例到期。

动画创建 `100586E0` 使用现有的 Anim 构造函数、标志 `600`、SetOwnerObject、循环字节 255 与保留的来源阵营。动画指针到期接收器 `10046F20 -> 10058770` 只清除所持引用。指针缺失不会自行重生；隐藏转可见才会。替换动画时，Create 先发布新引用，再执行旧的 UnInit，然后设置 owner/iterations/House。它前置的可见性门会保留旧动画。Reapply 在调用 Create 之前不会清除它。现有的到期索引从附着所有者身上取得引用。

Remove `6F6AC9 -> 1004B140 -> 100588E0` 销毁所持动画，并且仅在向量非空时设置隐藏标志。默认效果保持暂停；带 DiscardOnEntry 的效果被移除。Techno 析构函数 `6F4500 -> 10046FA0 -> 10042C30` 在原版语音尾部之前销毁剩余动画。两者都复用现有的 Anim UnInit/到期/声音/延迟删除所有者。

## 附着速度

`GameEntity::recompute_ares_attached_stats` 持有原生 `100460A0` 的速度分支。它读取同一个有序实例向量。`FootSpeedState` 把永久补给箱基准（Ares TechnoExt+90）与派生的 Foot+580 输出分开；只有它的方法会写这些私有字段。派生缓存会存档并参与哈希，绑定规则的快照恢复会拒绝与基准或保留效果不一致的缓存。自动布局摘要覆盖该缓存。

新附着在动画构建之后汇总（`1005869F`）。公共更新会先压缩所有已过期实例，然后只重新计算一次（`10058F79`）；Remove 仅在 DiscardOnEntry 移除了实例时才汇总（`1004B197`）。速度补给箱接受者（`1005FA00`）按永久基准准入，写入基准，然后重新计算。刷新、指针到期、可见性变化与销毁都不会凭空产生汇总写入。

该功能还保留已安装 Ares 的速度补给箱类别门：Speed1 在测试永久基准后直接跳到 481D52，绕过原版的飞机排除。Speed2 拒绝 WhatAmI3——原版 vtable 将其识别为 AircraftType 而非 Aircraft2。因此受支持的地面显示 Foot Actor（Unit1、Aircraft2 与 Infantry15）共用 Ares 的基准准入。没有 Ares 的游戏保留两条原有的飞机排除。生产代码中的一张小类别/基准表同时校验两份配置；这次准入检查并不推出飞机飞行速度或自然补给箱可达性的等价。

现有的 `current_type_speed`/Foot 取值函数按其原有的阵营、截断、FASTER 与速度分数顺序消费有效乘数。Drive/Ship、Walk、Hover、移动就绪与目标提前量都已共用该取值函数；没有一处再次乘 AttachEffect。折叠经现有的确定性算术所有者保留原生有序 x87 状态，直到存入 binary64。当前 Rust 的 Fly、Jumpjet 与 Rocket 运动不读这个 Foot 取值函数；开启 Phobos 时，Fly（`0x4CDA78`）与 Jumpjet（`0x54D138`）自行应用同样的系数。未开启时，它们的附着速度消费行为仍未被这条 Drive 链证明；该源码观察不能证明原生不需要这类支持。

[四份原生速度历史](../../tools/rules_oracle/ares_attach_speed.json)覆盖刷新/到期、先前已有速度补给箱、减速时拾取补给箱后重复拒绝与 DiscardOnEntry，以及与中性附着共存。其[生成脚本](../../tools/rules_oracle/ares_attach_speed.py)复用现有的原生探针，执行真实的读取器、汇总、补给箱钩与公共 Foot 取值函数。这些历史与保留的六份中性历史分开执行；断言输出投影不会重跑，也不会从 Rust 推导数值基准。[元数据](../../tools/rules_oracle/ares_attach_speed.meta.json)记录原生标识与给定的世界边界。

在这些有界对照中，文本 `0.2` 存为 `3FC9999999999999`；原始速度 10 变成 1 而非 2。先前的 1.2 补给箱使减速后的速度为 2，到期后恢复为 11。Drive Process 与父子弹是 Rust 生产集成检查，不是原生移动距离基准。父级空爆起爆先到达共享预效果，之后才是其子级扇面。未实现的空爆扇面仍是独立的弹丸残留；本链不伪造它。

## 附着火力

同一 `100460A0` 所有者现在还从永久火力补给箱基准（Ext+80）折叠 FirepowerMultiplier。每个有序条目在 `10046180` 溢出为 binary64；这与 Foot 速度累加器保留的 x87 栈不同。`CrateMultipliers` 私有持有该基准与已提交的 Techno+160 输出。选取器与重复接受者检查读取基准，而现有的 FireAt 与 EstimateDamage 查询读取有效输出。阵营与 FIREPOWER 等级乘数仍保持各自原有的下游顺序。没有第二份逐次射击/目标扫描乘数，也没有效果列表。

被接受的补给箱接受者会在自己的回调与下一个接受者之前立即重新计算，正如 `1005F997..1005F99D` 所做。Ares Firepower1 在基准测试之后绕过原版 Is_Armed 排除；没有 Ares 的游戏保留该排除。刷新、指针到期、可见性与销毁维持现有的不汇总边界。到期与实际 Discard 移除会经速度所用的同一所有者重新计算一次。

[两份原生历史](../../tools/rules_oracle/ares_attach_firepower.json)、其[生成脚本](../../tools/rules_oracle/ares_attach_firepower.py)与[元数据](../../tools/rules_oracle/ares_attach_firepower.meta.json)覆盖非恒等读取器、效果之前/期间的补给箱、重复拒绝、刷新、到期、按序累乘因子、Discard、阵营/等级阶段与负伤害旁路。原生 FireAt 伤害片段与完整估算器读取由原生汇总写入的同一个 actor+160；没有注入任何预期因子。原生覆盖不含完整 FireAt、Bullet/生命提交与扫描调度器。另有 Rust 生产集成跟踪一颗真实父子弹走完效果、下一发/生命值、共享扫描扣减与恢复。两项指定的火力测试在启用 Ares 的 R25 集成运行中通过。该批次因 7 项无关夹具检查以 101 退出；优化构建的生产验收仍待完成。

存档保留私有的可选派生火力值，并在恢复前按永久基准与规范有序条目校验。没有 Ares 的游戏保持自己的哈希流；有效值与基准值不同时追加一条仅 Ares 的哈希记录。待删除的 Actor 保留原生析构函数的不重算行为。

## 证据与限制

[原生对照](../../tools/rules_oracle/ares_attach_effect.json)与其[可复现工具](../../tools/rules_oracle/ares_attach_effect.py)执行六份历史：另一来源的重复命中、外部动画指针到期、Remove/脱离 Limbo/析构函数、DiscardOnEntry、取消隐藏前的新命中，以及跨隐身切换的动画重置。后两份作为一次增量批次执行，没有重放最初四份。[元数据](../../tools/rules_oracle/ares_attach_effect.meta.json)固定 Ares 标识、执行的入口点与显式世界服务边界。动画内部 RNG、渲染、构造函数与 Detach 级联在此不做原生仿真；Rust 集成另行驱动生产所有者。这些对照不构成整体 mod 或像素级一致的结论。

`ForceDecloak` 在新条目动画/汇总工作或非累积刷新之后调用现有的 `CloakRuntime::start_uncloaking` 所有者。已安装 Ares 的 `AttachEffectTypeClass::Attach`（`0x100586A4..0x100586C0`）以置位的声音抑制参数调用原版 `StartUncloaking`（`0x007036C0`）。状态 1/2 进入解除隐形；状态 0/3 保留各自时钟与进度。效果到期不会逆转这一转换。没有引入额外的隐身计时器或状态，没有 Ares 的游戏保留原版读取器/分派。

地面弹头装甲效果对永久补给箱基准与有效装甲都使用现有的补给箱乘数所有者。Ares `RecalculateStats`（`0x100460A0`，装甲循环 `0x10046192..0x10046199`）从 Ext+88 开始，按序乘入各效果并发布到 Techno+158。现有的原版 ReceiveDamage 与 EstimateDamage 消费方读取该有效值。Armor1/Armor2 补给箱钩（`0x1005F840`/`0x1005F870`，[Ares Crates.cpp](https://github.com/Ares-Developers/Ares/blob/master/src/Misc/Crates.cpp)）先测试/写入基准，再在下一个接受者之前重新计算。到期与 DiscardOnEntry 经共享的附着生命周期恢复基准。基准与有效装甲都会存档、哈希并在恢复时校验；新增的存档字段仅 Ares 使用。未启用 Ares 的游戏保留自己的状态与哈希。

设置 `AttachEffect.TemporalHidesAnim=yes` 后，超时空军团兵等单位抹除目标时，附加动画会隐藏。效果及其属性加成仍然保留。如果攻击中断，目标恢复正常更新时会重新创建动画。该设置对单位或建筑自身的效果和弹头施加的效果都生效。

飞行中的飞机按一半距离判定。位于效果范围边缘时，小数距离的取整仍可能存在差异。随机数由动画创建逻辑处理。尚待手动实机验证。

## 自有效果与临时隐形

TechnoTypeExt 的内嵌描述符（构造函数 `0x1003CA84`）与弹头使用同一个 `ReadINI` 读取器（`0x10058A50`，调用者 `0x1003E8D4`）。保留的层、默认值与已注册动画查找都沿用现有的规则所有者。`Cloakable.Allowed` 默认为 true（`0x1003C9D7`，在 `0x1003EBEF` 读取）。

现有附着所有者保存初始/重复等待与已应用或已禁用状态。安装的分配处 `0x10042CD7` 用 INT_MAX 播种等待；更新 `0x10058F82..0x10058FE7` 在首次使用时替换为 InitialDelay。正等待在 Actor 实际访问时递减；零会尝试共享的 Attach 所有者，负等待保持挂起。Limbo、乘客与超时空锁存会暂停整个更新。停用会让当前类型自有的条目到期，而到期会在同一次访问的挂起状态处理之前装入 Delay。带 DiscardOnEntry 的移除不会重置已应用状态（`0x100588E0`）。

RecalculateStats（`0x100460A0`，隐身形 OR 在 `0x1004617D`）把规范效果向量中的临时隐形能力投影到现有的隐身所有者。它保留永久补给箱授予；Cloak1（`0x1005F8D0`）另行检查类型/等级能力、该永久授予与 Cloakable.Allowed。到期让正常的隐身时钟经解除隐形转换继续运行。序列化、哈希与恢复一致性检查覆盖等待与派生能力。

现有的 Foot 隐身生成器消费该能力。已安装的 ShouldNotCloak（`0x10043A40`）检查实际持有的降落伞动画、Allowed、停用、EMP、瘫痪与超时空状态。CloakStop 使用现有的 Is_Moving 查询（`0x10048250`）；正常计时器、战斗距离查询与隐身转换保留各自的所有者。固有自隐身不应用原版地面高度限制（`0x10043990`）。

这覆盖无武装地面自隐身路径。依赖电力与仅部署状态才能隐身的路径、自定义隐身阶段/高度与声音覆盖、驾驶员死亡与 CloakSkipTimer 生成器、被动发电机高度准入，以及建筑隐身 AI，仍需要各自的链。使用这些机制的配置不因本次改动而被认定为等价。没有新增 RNG 抽取；效果动画沿用现有构造函数与分离生命周期。

## 附着装填时间

同一附着所有者从共享描述符读取器（`0x10058AF4`，描述符+28）折叠 `AttachEffect.ROFMultiplier`。已安装 Ares 的 `TechnoExt::RecalculateStats`（`0x10046184..0x1004618B`）从 1 开始，每乘入一个有序因子就溢出为 binary64，然后在 `0x10046130..0x10046134` 提交 Ext+78。派生值会存档、哈希，并在恢复时按规范条目校验。它沿用现有的创建、到期与 DiscardOnEntry 重算边界，包括自有效果。

共享的 `TechnoClass::GetROF` 移植在已安装的 `TechnoClass_GetROF_AttachEffect` 钩（`0x10047A40`，原位置 `0x6FD0BF`）消费它：在载入武器 ROF 之后，乘入阵营偏置并加上抖动之前。把它作用到最终整数装填值上会得到不同结果。建筑钩（`0x10047A60`，位置 `0x6FCFA4`）绕过原有的 Ammo>1 返回。声波/活动粒子与连发中途返回不会到达 ROF 钩。FireAt、C4 与炮手交接都使用现有的快照/查询所有者。应用与到期从不改写已在运行的重新装填计时器，这与 [Ares 的装填采样规则](https://ares-developers.github.io/Ares-docs/new/attacheffect.html)一致。

两项重点回归覆盖四组已执行的原生数值对照、没有 Ares 时的原版结果/RNG，以及真实的 Bullet/FireAt/ObjectAI 到期加存档/恢复链。没有新增 mod 资产、原生工具或执行语料。这不实现另行记录的 MobileFire=no 停止装填调用者；所选地面武器调用者使用 MobileFire 的默认值 yes。
