---
layout: default
title: "Ares UnitDelivery"
lang: zh-CN
---

# Ares UnitDelivery

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

规则以 Ares 方式读取的游戏（随游戏附带 `ares.mix`）在每个构建里都会读取并执行以下键（`RuleSet::ares_form`，见 [Ares](ares.md)）；其他游戏保留原来的超级武器。

```ini
[SuperWeaponTypes]
; 在你的 mod 里使用下一个未占用的列表索引。
0=ReinforcementSpecial

[ReinforcementSpecial]
Type=UnitDelivery
Action=Custom
IsPowered=no
RechargeTime=1
Deliver.Types=MTNK,MTNK
SW.Deferment=20
Deliver.Owner=invoker
Deliver.BaseNormal=yes
; SW.ActivationSound=SomeSound
```

在常规的 InfantryTypes、VehicleTypes、AircraftTypes 或 BuildingTypes 列表里注册载荷。必须由提供者建筑或一个普通触发授予来提供那个保留下来的超级武器实例。本扩展不会自行授予。

## 出处

最初由 **baixiong443** 实现。他把交付队列、放置选择器与相关场景归功于自己早年的 ra2-mono 工作，并按照 VERA 的 GPLv3 贡献了这处改动。审查期间捐赠仓库不可用；其源码与历史未经过独立核实。

实现使用 VERA 现有的状态与生命周期所有者。[Ares UnitDelivery 文档](https://ares-developers.github.io/Ares-docs/new/superweapons/types/unitdelivery.html)与 [Ares 激活源码](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/SWTypes/UnitDelivery.cpp)提供兼容性参考。不加载任何 Ares DLL 或 C# 模拟。

## 支持的行为

- `Deliver.Types` 保留重复项，并在按顺序读取规则时解析出存在的、类别不同的类型。省略或留空的读取保留先前的值；`none` 清空列表。未知或有歧义的名字跳过。
- `SW.Deferment` 是每种 Ares 类型共用的通用超级武器读取（用 Ares 的整数解析器，因此 `$30` 就是 30）。它解析不了的文本会保留更早一层读到的值。未设置与负值等待 20 帧（`SW_UnitDelivery::Activate`、`10075920`）；零则立即交付。待处理请求会冻结载荷、解析后的所有者、目标、设置与截止时刻。它们使用回绕的模拟帧时钟，并在全局超级武器效果阶段按最新优先运行。
- `Deliver.Owner` 接受 invoker、Neutral、Special 与 Civilian。这些通过共享的 House 所有者解析出存在的阵营；Civilian 按阵营顺序取第一个匹配的阵营。缺少必需的阵营时拒绝准入。
- 步兵、车辆、飞机与建筑走常规的构造函数、入场与 Unlimbo 所有者。附近放置受地图尺寸约束；每个载荷各尝试一次，搜索耗尽时通过常规清理所有者处置它持有的构造函数。建筑的搜索以目标为中心摆放占地。
- 地面飞机候选还要通过共享的地面地形/占用检查。Foot 放置保留选定的桥面、甲板坐标与占用。现有的按类别放置规则仍然适用。
- 人类拥有的机动单位获得 AreaGuard；AI 拥有的获得 Hunt。这遵循公开的 Ares 3.0/捐赠者行为；当前 Ares 源码对人类使用 Guard。建筑以 Guard 结束。BalloonHover/JumpJet 类型获得共享的放置后 Scatter，使其正常的飞行所有者能够起飞。
- `Deliver.BaseNormal=no` 是一个实例标志，由通用建造区域查询读取，包括盟友建造区。它在被捕获与存档/读档后仍然保留，且不改变共享的 BuildingType。
- `SW.ActivationSound` 按固定的 SOUNDMD 目录解析。未知名字保留先前的有效提示音；显式 `none` 将其清除。请求到期时，在放置载荷之前发出一次定位提示音。常规发射事件在接受时发生，因此充能与选择清理不必等待。

## 持久性与兼容性限制

私有的待处理队列与每建筑标志会被保存并参与哈希。空队列或默认标志不会给原版哈希增加输入。解析后的扩展开关进入规则哈希。改动后的位置规则、模拟与实体记录会改变存档布局 id，因此旧存档会被拒绝。

空载荷、无效目标、缺失所有者与不支持的充能消耗会在扣充能或产生效果之前拒绝。即使作者写了 PreClick 或 PostClick，该类型仍是一次点击。缺失的或 Custom 的 Action 会统一折算为 ParaDrop，以便图标准入。光标取处理类型的 SWTypeExt `Cursor`（默认是 Attack，因为 `SW_UnitDelivery::Initialize` 不设置）与 `NoCursor`（Disallowed）；见 [ares-cursors.md](ares-cursors.md)。显式写成其他动作的保留其通常含义。扩展标识符不能进入原版 EVA 表，也不能充当原生 PreDependent 类型。

可用性由共享的原生/Ares 建筑门槛共同决定。已接受的请求即使提供者随后丢失，也保持冻结。一次合法发射若找不到合法放置，会消耗其充能且没有重试队列。一次性授予在接受时消耗；其排队的效果仍会完成一次。

放置遵循 PlaceUnits（`10075A60`）：每个载荷按 `Deliver.Types` 顺序，从目标减去自身范围一半的位置向 MapClass::NearByLocation（Find_Nearby_Passable_Cell `0x56DC20`）询问一次。建筑以自己的地基（带裙边时连同高度）按 Track/Normal 加占用测试（Ares 的 `buildable`）搜索，或者不带占用测试按 Float 搜索；Foot 类型用自己的 SpeedType 与 MovementZone，飞机按 Track/Normal，两者都是 1x1。不检查区域、覆盖层、高度或洞穴，不考虑桥面格，也不考虑目标格，因此选点只是帧计数器取模，不抽取 RNG；PlaceAnywhere 建筑直接取锚点。在该格的坐标处执行一次 Put，朝向取 Ares 的 DirType `(GetCellIndex & 7) << 5`，于是朝向跟随该格的 X；Put 被拒则对载荷执行 UnInit。构造函数、步兵放置与 Scatter 各自保留自己的模拟 RNG 抽取。

3.0 不读取 `Deliver.Buildups`（SW+0x4A8，默认 true）：建筑在 Put 之前排入 Construction 并逐步建起，被其所有者 DiscoveredBy，并置位就绪字节（`+0x6DD`）。载荷若未供电（IsPowered `100454F0`）或需要缺席的操作员（IsOperated `10045440`），会被 Deactivate，建筑的阵营随后重新检查科技树。

常见的[资金](ares-superweapon-money.md)与[目标选择/表现层](ares-generic-warhead.md)所有者同样为 UnitDelivery 服务。它的默认自动模式仍是 ParaDrop。Foot 载荷执行的任务在 Put 之后排队（人类为 AreaGuard，电脑为 Hunt），而 Ares 是在 Put 之前排 Guard 或 Hunt。实现与合成回归场景并不证明与任何单一 Ares mod 或可执行程序达到 Ares 对等。
