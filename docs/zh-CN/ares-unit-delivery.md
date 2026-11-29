---
layout: default
title: "可选的Ares单位交付"
lang: zh-CN
---

# 可选的Ares单位交付 <a id="optional-ares-unitdelivery"></a>

[English](../ares-unit-delivery.md) · **简体中文** · [Deutsch](../de/ares-unit-delivery.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


其规则以Ares方式读取的游戏（它附带`ares.mix`）在每个构建中读取并播放这些键（`RuleSet::ares_form`，[Ares](ares.md)）；其他游戏保留原来的超级武器。

```ini
[SuperWeaponTypes]
; Use the next unused list index in your mod.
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

在正常的 InfantryTypes、VehicleTypes、AircraftTypes 或 BuildingTypes 列表中注册有效负载。提供者建筑或正常触发补助金必须提供保留的超级武器实例。此扩展不会自行授予。

## 出处 <a id="provenance"></a>

最初由 **baixiong443** 实现，他将交付队列、放置选择器和场景归因于他们早期的 ra2-mono 工作，并在 VERA 的 GPLv3 下贡献了此更改。审查期间捐赠者存储库不可用；它的来源和历史尚未得到独立证实。

该实现使用 VERA 的现有状态和生命周期所有者。 [Ares UnitDelivery documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/types/unitdelivery.html) 和[Ares activation source](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/SWTypes/UnitDelivery.cpp) 提供兼容性参考。未加载 Ares DLL 或 C# 模拟。

## 支持的行为 <a id="supported-behavior"></a>

- `Deliver.Types` 在读取的有序规则中保留重复项并解析现有的、类别不同的​​类型。省略或空的读取保留先前的值； `none` 清除列表。未知或不明确的名称将被跳过。
- `SW.Deferment` 是读取每个 Ares 类型共享的通用超级武器（Ares 的整数解析器，因此 `$30` 是 30）。它无法解析的文本会留下较早层读取的值。未设置和负值等待 20 帧（`SW_UnitDelivery::Activate`、`10075920`）；零立即交付。待处理的请求会冻结有效负载、已解析的所有者、目标、设置和截止日期。他们使用包装模拟帧时钟并在全局超级武器效果阶段运行最新的优先。
- `Deliver.Owner` 接受调用者、中立者、特殊者和平民。这些通过共享房屋所有者解决现有房屋；平民按照房屋顺序选择第一个匹配的房屋。缺少所需的房屋将拒绝入场。
- 步兵、车辆、飞机和建筑物使用正常的建造者、入口和Unlimbo所有者。附近的位置受地图尺寸限制；每个有效负载都会进行一次尝试，并且耗尽的搜索会通过正常的清理所有者处置其保存的构造函数。建筑物搜索将足迹集中在目标上。
- 地面飞机候选人还通过了共享地面地形/占领检查。脚的放置保留了所选的桥梁平面、甲板坐标和占用。现有的特定于班级的安置规则仍然适用。
- 人类拥有的移动设备接收区域卫士； AI 拥有的手机接收 Hunt。这遵循已发布的 Ares 3.0/捐赠者行为；当前的Ares源使用人类守卫。建筑物在守卫处完成。 BalloonHover/JumpJet 类型接收共享的放置后分散图，允许其正常航班所有者升空。
- `Deliver.BaseNormal=no` 是由公共构建区域查询读取的实例标志，包括盟友构建。它在捕获和保存/加载后仍然存在，并且不会更改共享的 BuildingType。
- `SW.ActivationSound` 根据固定的 SOUNDMD 目录进行解析。未知的名字保留了先前的有效提示；显式的 `none` 会清除它。当请求到期时，在有效负载放置之前发出一次位置提示。正常的启动事件发生在接受时，因此充电和选择清理不会等待。

## 持久性和兼容性限制 <a id="persistence-and-compatibility-limits"></a>

保存并散列专用待处理队列和每个建筑物的标志。空队列/默认标志不添加库存哈希输入。解析的扩展设置输入规则哈希。更改的位置规则、模拟和实体记录会更改保存布局 ID，因此旧的保存将被拒绝。

空的有效载荷、无效的目标、失踪的所有者和不受支持的电荷消耗在电荷或效果之前被拒绝。即使创作了 PreClick 或 PostClick，该类型仍保持一键式。缺失/自定义操作一旦标准化为 ParaDrop 即可客串入场。光标是处理类型的 SWTypeExt `Cursor`（默认攻击，因为 `SW_UnitDelivery::Initialize` 没有设置）和`NoCursor`（不允许）；参见[ares-cursors.md](ares-cursors.md)。明确的其他操作保留其正常含义。扩展标识符无法进入库存 EVA 表或充当本机 PreDependent 类型。

可用性由共享的本地/Ares建筑大门组成。如果后来丢失了提供者，已接受的请求将保持冻结状态。没有合法放置的有效启动会消耗其费用，并且没有重试队列。一次性补助金在接受时消耗；他们的排队效果仍然完成一次。

放置遵循 PlaceUnits (`10075A60`)：每个有效负载按照 `Deliver.Types` 顺序，从小于其一半范围的目标询问 MapClass::NearByLocation (Find_Nearby_Passable_Cell `0x56DC20`) 一次。建筑物以其地基（带有围兜的高度）作为轨道/正常进行占用测试（Ares'`buildable`）进行搜索，或者在没有它的情况下进行浮动；具有自己的 SpeedType 和 MovementZone 的脚类型，作为轨迹/正常的飞机，均为 1x1。没有区域、覆盖、高度或洞穴测试，没有桥接单元，也没有目标单元，因此选择是帧计数器模数并且不绘制 RNG； PlaceAnywhere 建筑占据了主导地位。 1 放置在单元格的坐标处，Ares 的 DirType (GetCellIndex & 7) << 5 单元格，因此面遵循其 X； a 拒绝 Put UnInits 有效负载。建造者、步兵部署和分散保留自己的模拟 RNG 抽签。

3.0 不读取 `Deliver.Buildups`（SW+0x4A8，默认为 true）：建筑物在其 Put 之前将 Construction 排队并建立起来，由其所有者发现并设置其就绪字节（`+0x6DD`）。未通电的有效负载 (IsPowered `100454F0`) 或需要缺席操作员 (IsOperated `10045440`) 的有效负载将被停用，并且建筑物的房屋会重新检查其科技树。

常见的[money](ares-superweapon-money.md) 和[targeting/presentation](ares-generic-warhead.md) 所有者也提供UnitDelivery 服务。它的默认自动模式仍然是 ParaDrop。 Foot 负载执行的任务在其 Put 之后排队（对于人类来说是 AreaGuard，对于计算机来说是 Hunt），而 Ares 在其之前排队 Guard 或 Hunt。实现和综合回归场景不与任何一个 Ares mod 或可执行的 Ares parity 建立兼容性。
