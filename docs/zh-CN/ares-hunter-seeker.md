---
layout: default
title: "Ares HunterSeeker 发射"
lang: zh-CN
---

# Ares HunterSeeker 发射 <a id="ares-hunterseeker-launch"></a>

[English](../ares-hunter-seeker.md) · **简体中文** · [Deutsch](../de/ares-hunter-seeker.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


发布 `ares.mix` 的游戏会识别 `Type=HunterSeeker` 并在每个构建中读取其扩展密钥 ([Ares](ares.md))；其他游戏没有。

启动处理程序遵循已安装的 Ares `SW_HunterSeeker::Activate` (`0x10072850`) 及其构建回调 (`0x10072190`)。配置保留在排序的规则处理器中；生成的单位使用现有的建造、放置、任务、目标和清理所有者。

- `HunterSeeker.Type` 命名现有的 VehicleType。未设置/空值使用触发端的`HunterSeeker` 指针。未知的标量名称保留较早的值；读者不会分配缺失的类型。
- `HunterSeeker.Buildings` 命名现有的 BuildingType。空列表使用`[SpecialWeapons] HSBuilding`。建筑物按照房屋保留的建筑顺序进行参观。 `SW.MaxCount` 默认为 1，并计算成功的展示位置；负值会消除该计数限制。失败的构造函数将被丢弃。
- `Action` 被强制为 None。直接点击立即启动，无需目标光标。常见的自动瞄准模式是HunterSeeker；手动/自动策略、充电和演示使用共享的超级武器所有者。
- 每个生成的单位都保留其发射室和超级武器身份，以用于目标捕获和保存。飞行机使用共享目标设置器和场景 RNG 获取初始合格目标；其他运动机的获取方法仍然是空操作。收割机接收区域警卫，其他人接收攻击。
- `HunterSeeker.RandomOnly`，公共效果蒙版和`HunterSeeker.Ignore`控制初始目标池。忽略在有序读取中保留并参与模拟配置哈希。
- 成功激活先于延期费用结算，遵循常见的`SWTypeExt::Launch` (`0x10032ED0`)。没有可用建筑物的启动仍会消耗准备度，但不支付费用。 GenericWarhead 和 UnitDelivery 使用相同的激活/结算边界。
- `EVA.Ready`、`EVA.Activated` 和`EVA.Detected` 按读取顺序解析固定的 EVAMD 目录。未知的后来名称保留了先前的绑定；除非该名称本身已注册，否则明确无清除。 HunterSeeker默认为`EVA_HunterSeekerReady`、`EVA_HunterSeekerLaunched`和`EVA_HunterSeekerDetected`；未注册的默认值是静默的。就绪是本地的，检测使用现有的敌对建筑大门，发射使用监听者的 EVA 声音。在发出普通声音后，其排队的“就绪”条目将被删除。 GenericWarhead 和 UnitDelivery 共享这些读取器和播放消费者；库存重定向的超级武器保留其现有的公告路径。

这是一个有界的发射和初始捕获端口，加上飞行的三个钩子（`Ext/Techno/Hooks.HunterSeeker.cpp`）：

- 高度步长 (`FlyRuntime::step_height`)：不是运输船的 `HunterSeeker=` 飞行器在起飞时在 `HunterSeeker.EmergeSpeed` 爬升，否则在 `.AscentSpeed` (1004D930，钩子 0x4CDE64) 处爬升，并在 `.DescentSpeed` (1004DA20，钩子 0x4CDF54) 处下降，每个都由剩余距离限制。 TechnoType 键（Nullable<int>、`rules::ares_techno_type`）回落到`[General] HunterSeekerAscentSpeed`、`DescentSpeed` 和`EmergeSpeed`（Valueable<int>、0、LoadAfterTypeData 1002A800）。
- 着陆（1004D8A0，钩子 0x4CE85A，`sim::world::fly_landing`）：HunterSeeker 永远不会着陆。如果没有目标，其着陆回调将运行上面的获取；成功后，苍蝇停止着陆并恢复该类型的飞行高度，猎人断开其第一个无线电联系，排队攻击并开始攻击。

航班的其余部分（`Ext/Techno/Hooks.HunterSeeker.cpp`、`sim::hunter_seeker`）：

- 进程（1004D7A0，钩子0x4CCB84，在排队任务检查之前）：猎人放下一个离开游戏场、被铁幕或正在扭曲的技术目标（Assign_Target（NULL）），并且在没有目标的情况下运行着陆回调的重新获取块。
- 目标更新（1004DA90，钩子 0x4CD9C8，在 UpdateFlightMotion 中）：苍蝇的目的地跟随目标的 GetCoords 上升到单元地板，并且机身和炮塔面向它。未表示隧道中目标的管坐标。
- 水平步骤（1004DC30，挂钩0x4CF3D0）：在其目的地的`HunterSeeker.DetonateProximity`（否则`[General]`）内，带有技术目标的猎人引爆：目标，然后是猎人，获得武器0的伤害和弹头（ReceiveDamage，IgnoreDefenses），然后C4闪光并在猎人处Apply_area_damage，步骤返回0。在`.DescendProximity` FlightLevel混合内从该类型的飞行高度到目标的 Z（至少 10）；再往远处看，它会沿着它的正面向前看 10 个格，然后爬回到更高地面上的飞行高度。面向角度使用引擎的面向坐标内核 (`facing16_between`)，它可能与 YRpp 的 DirStruct 转换存在一个二进制角度单位的差异。
- 离开地图（1004E050，钩子 0x4D8D95，PerCellProcess 的退出）：猎人在 UnInit 之前用武器 0 击中其技术目标。

库存重定向的超级武器保留其现有的结算路径。不包含特定于模组的单位名称、资源读取器或资产。
