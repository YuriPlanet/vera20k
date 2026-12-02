---
layout: default
title: "Ares HunterSeeker 发射"
lang: zh-CN
---

# Ares HunterSeeker 发射

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

随游戏提供 `ares.mix` 时，`Type=HunterSeeker` 就能被识别，其扩展键在每个构建里都会读取（[Ares](ares.md)）；其他游戏则不会。

发射流程依照已安装 Ares 的 `SW_HunterSeeker::Activate`（`0x10072850`）及其建筑回调（`0x10072190`）。配置留在有序规则处理器里；生成的单位沿用既有的建造、放置、任务、目标与清理所有者。

- `HunterSeeker.Type` 指向一个已存在的 VehicleType。未设置或为空时，使用发射方阵营的 `HunterSeeker` 指针。未知的标量名称保留先前的值；读取器不会为缺失的类型新建对象。
- `HunterSeeker.Buildings` 指向已存在的 BuildingType。列表为空时使用 `[SpecialWeapons] HSBuilding`。建筑按阵营保留的建筑顺序依次访问。`SW.MaxCount` 默认为 1，统计的是成功放置的次数；负值会取消该计数上限。构造失败的直接丢弃。
- `Action` 被强制为 None。直接点击即发射，不需要目标光标。通用的自动瞄准模式为 HunterSeeker；手动/自动策略、充能与表现层都使用共享的超级武器所有者。
- 每个生成的单位都会保留自己的发射阵营与超级武器身份，供索敌与存档使用。飞行移动器用共享的目标设置函数和 Scenario 随机数取得初始合格目标；其他移动器的获取方法仍是空操作。收割机收到区域警戒，其余收到攻击。
- `HunterSeeker.RandomOnly`、通用效果掩码与 `HunterSeeker.Ignore` 控制初始目标池。Ignore 在有序读取之间保留，并参与模拟配置哈希。
- 成功激活先于扩展费用结算，与通用的 `SWTypeExt::Launch`（`0x10032ED0`）一致。没有可用建筑的发射仍会消耗就绪度，但不支付费用。GenericWarhead 与 UnitDelivery 使用同一处激活/结算边界。
- `EVA.Ready`、`EVA.Activated` 与 `EVA.Detected` 按读取顺序在固定的 EVAMD 目录里解析。后出现但未知的名称保留先前的绑定；显式 `none` 会清除绑定，除非该名称本身已注册。HunterSeeker 默认取 `EVA_HunterSeekerReady`、`EVA_HunterSeekerLaunched` 与 `EVA_HunterSeekerDetected`；未注册的默认值则静默。就绪提示是本地的，侦测使用既有的敌对建筑门控，发射使用监听者自己的 EVA 语音。排队中的就绪条目会在通用音效之后移除。GenericWarhead 与 UnitDelivery 共用这些读取器与播放端；原版重定向的超级武器保留各自的播报路径。

这是有范围的发射与初始索敌移植，另加飞行的三个钩子（`Ext/Techno/Hooks.HunterSeeker.cpp`）：

- 高度步进（`FlyRuntime::step_height`）：`HunterSeeker=` 的 Fly 若不是 Dropship，起飞时按 `HunterSeeker.EmergeSpeed` 爬升，其余时候按 `.AscentSpeed`（1004D930，钩子 0x4CDE64），下降时按 `.DescentSpeed`（1004DA20，钩子 0x4CDF54），各自受剩余距离限制。TechnoType 键（Nullable<int>，`rules::ares_techno_type`）回退到 `[General] HunterSeekerAscentSpeed`、`DescentSpeed` 与 `EmergeSpeed`（Valueable<int>，0，LoadAfterTypeData 1002A800）。
- 着陆（1004D8A0，钩子 0x4CE85A，`sim::world::fly_landing`）：HunterSeeker 永不降落。没有目标时，它的着陆回调执行上面的索敌；成功后飞行停止降落并取该类型的飞行高度，猎人断开第一个无线电联络，排入攻击并立即开始。

飞行的其余部分（`Ext/Techno/Hooks.HunterSeeker.cpp`、`sim::hunter_seeker`）：

- 处理（1004D7A0，钩子 0x4CCB84，在排队任务检查之前）：猎人会放弃已离开战场、被铁幕保护或正被传送走的技术目标（Assign_Target(NULL)）；没有 Target 时，执行着陆回调里的重新索敌段。
- 目标更新（1004DA90，钩子 0x4CD9C8，位于 UpdateFlightMotion）：Fly 的目的地跟随目标 `GetCoords` 抬高到格子地面高度，机身与炮塔朝向也随之对齐。隧道内目标的发射管坐标未实现。
- 水平步进（1004DC30，钩子 0x4CF3D0）：距目的地进入 `HunterSeeker.DetonateProximity`（未设则取 `[General]`）以内时，带着技术目标的猎人自爆：目标与猎人依次承受武器 0 的 Damage 与 Warhead（ReceiveDamage，IgnoreDefenses），接着在猎人处播放 C4 闪光并调用 Apply_area_damage，该步返回 0。距离在 `.DescendProximity` 以内时，FlightLevel 从该类型的飞行高度混合到目标的 Z（至少 10）；更远时，它沿朝向往前看 10 格，遇到高地再爬回自己的 FlightLevel。朝向角使用引擎的坐标朝向内核（`facing16_between`），与 YRpp 的 DirStruct 换算可能相差一个二进制角度单位。
- 离开地图（1004E050，钩子 0x4D8D95，PerCellProcess 的退出）：猎人在 UnInit 之前用武器 0 命中其技术目标。

原版重定向的超级武器保留既有的结算路径。本页不涉及 mod 专有的单位名称、资源读取器或资源文件。
