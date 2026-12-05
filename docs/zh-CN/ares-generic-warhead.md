---
layout: default
title: "Ares 通用弹头"
lang: zh-CN
---

# Ares 通用弹头

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

附带 `ares.mix` 的游戏会在每个构建中读取并执行这些键（[Ares](ares.md)）；其他游戏保留原版超级武器。

VERA 支持一个初版、由 INI 选择的 `Type=GenericWarhead` 实现：它在选定格子引爆一个已有弹头，而不生成弹丸。原版超级武器类型保持原有行为。

```ini
[SuperWeaponTypes]
; 在你的 mod 里使用下一个未占用的列表项。
12=ExampleStrike

[ExampleStrike]
Type=GenericWarhead
SW.Warhead=ExamplePayload
SW.Damage=75
RechargeTime=3
IsPowered=yes
Action=Custom
SidebarImage=YOURICON
SW.AITargeting=Offensive

[ExamplePayload]
CellSpread=2
PercentAtMax=0.5
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%

[YOURBUILDING]
SuperWeapon=ExampleStrike
```

该建筑还必须是正常注册的 BuildingType。若它的第一个槽位已提供另一个超级武器，就用 `SuperWeapon2` 槽位。请为你的 mod 提供常规的美术与建造图标资源。

## 支持的行为

- `SW.Warhead` 通过有序的规则类型注册表解析，它可能是该弹头的唯一引用。后续层会保留省略的引用，也可以用 `none` 清除。
- `SW.Damage` 是有符号整数，默认 0。没有隐含的武器或默认弹头。弹头缺失或为空时拒绝发射，且不消耗充能。
- 伤害走既有的区域伤害所有者，涵盖 Verses、CellSpread、伤害接收者、归属判定与摧毁后果。落点在目标格子中心，有桥面时落在桥面上。共享的伤害动画与战斗灯光所有者在伤害之后运行。
- 伤害来源是该所有者建筑序列中第一座仍存活、可运转、提供此超级武器且满足所配置范围的建筑；它的 `DamageSelf` 决定能否伤害自身。若不存在符合条件的建筑（例如触发器授予的超级武器），伤害仍记在开火阵营名下。
- 正常的授予、命令分派、充能、一次性消耗与存档都沿用既有的超级武器实例，不引入并行的超级武器状态。与 Ares 的新类型动作一样，该类型使用默认的攻击光标（接受 `Action=Custom`）；用户设置的 `PreClick`、`PostClick` 与 `PreDependent` 标签无法把它变成两段式超级武器。
- `SW.AITargeting=Offensive` 是处理器的默认值，在类型的第一次规则读取时设定一次，因此在后续层才变成 GenericWarhead 的类型，会保留其第一个 `Type` 处理器当时存入的模式。目标选择、约束、手动/自动掩码与范围都属于通用 SWType 元数据，与 `Type=UnitDelivery`、`Type=HunterSeeker` 共享，不再在载荷里重复。
- `SW.UseAITargeting=yes` 让左键点击排队给自动选择器，而不是进入目标光标。选择器的结果不会再用手动掩码复检。脚本发射仍保留其显式格子。
- `SW.AutoFire=yes` 同时启用了人类阵营的策略钩子。`SW.ManualFire` 只在 AutoFire 开启时限制建造图标。后台 AI 的失败不会产生本地拒绝提示。
- `SW.Designators`/`SW.Inhibitors` 按建造顺序解析既有的、类别互不相同的 TechnoType。`SW.AnyDesignator`/`SW.AnyInhibitor` 使用同一个收集器。`DesignatorRange`/`InhibitorRange` 是可空的整数覆盖；省略时用 Sight，后续的非法值保留先前的覆盖。
- `Message.InsufficientFunds` 与 `Message.CannotFire` 使用既有的 CSF、消息列表、颜色、过期与插入音效所有者。`Message.FirerColor` 与 `Message.Color` 选择样式。就绪判断先于资金判断，然后是 UseAI 约束；排队的 UseAI 选择器失败时也会通知其所属玩家。

共享解析器能识别已安装 Ares 表里的 21 个模式名。这并不表示每个选择器都已实现：Stealth、Base、MultiMissile、EnemyBase 与 LightningRandom 仍会拒绝选择。次级防御的首选格写入器也仍待实现。被重定向的原版超级武器会保持现有分派，直到其 Ares 依赖被移植。生产路径对 PsychicDominator 的选择已有重点覆盖，包括首个最大值并列、指定者/抑制者与排队拒绝。

## 移植来源

最初实现与所报告的 ra2-mono 移植均由 **baixiong443** 完成。贡献者指认早期来源为 `src/Ra2.Logic/Domains/SupportSuperweapons/SuperweaponTargetPreflight.cs`，在 ra2-mono 提交 `299548d1` 处的 SHA-256 为 `CEF5E67CE6EE0B8D09CEB193D474A5C23F36CDBA619249D791DD262C99ECF4D7`，并按 VERA 的 GPLv3 贡献此改动。评审期间无法访问该供体仓库，其内容、哈希与历史未经独立核实。下表的映射记录的是贡献者的说法。评审依据的是提交的 Rust、它的生产消费方以及可得的 Ares 官方源码。

| ra2-mono 源码 | Rust 改法 |
| --- | --- |
| `TryParseTargetMask`、`TryParseHouseMask` | 改为 Ares 自己的读取器（`0x10034430`、`0x100341D0`）：`TargetMask::read_ares`、`HouseMask::read_ares` |
| `Evaluate` 及其输入/结果类型 | `evaluate_target`；同样的地形/内容/阵营/黑幕/范围门控顺序，拒绝原因带类型 |
| `ResolveSuperweaponLaunchSites` | VERA 保留的阵营建筑列表与共享的可运转状态查询；没有照搬 OOP/ECS 桥接 |
| `EvaluateSuperweaponTargetPreflight` | 只读的占用、同盟与黑幕观测；同一套门控同时服务光标、命令与 AI |
| `TryQueueSupportWarheadSuperweapon` | 既有的 VERA 同步区域伤害所有者、载荷校验与来源阵营归属 |
| GenericWarhead 阵营过滤回归 | 用普通 HP 伤害替代 ra2-mono 的 AttachEffect 观测；目标条件永不取代弹头过滤 |

有意的边界与改动：

- 这套通用策略对 GenericWarhead、UnitDelivery 与 HunterSeeker 执行。自动条件与手动条件互相独立，并从所选的原生目标模式取默认值；原版分派仍单独保留。
- 支持 `SW.RequiresTarget`、`SW.RequiresHouse`、`SW.AIRequiresTarget`、`SW.AIRequiresHouse`、`SW.FireIntoShroud`、`SW.RangeMinimum` 与 `SW.RangeMaximum`。四个掩码只接受 Ares 的逗号分隔名称（`land`、`water`、`empty`、`infantry`、`units`、`buildings`、`all`、`none`；`owner`、`allies`、`enemies`、`team`、`trump`、`others`、`all`、`none`），逗号两侧不得有空格。未知名称会保留更早规则层的值，与 Ares 一致。范围限制含端点；负限制视为禁用。缺失或未激活的发射者无法满足所配置的范围。
- SWType 元数据使用共享的 Ares 取值读取器，保留 binary64 范围，并在读取失败后保留早先的值。非有限或反向的范围会被拒绝。查询使用隔离的原生格子回退状态，因此悬停不会改动权威的共享 Dummy。
- 纯内核保留了源码里的逐发射者范围覆盖，但 GenericWarhead 没有产生逐发射者覆盖的代码。EMPulse 武器射程回退、测试用的合成发射者以及额外的 Ares 可用性规则都没有移植进这个 PR。发射点使用 VERA 既有的提供者所有者，包括原生的 `AuxBuilding` 前置条件。
- ra2-mono 的延迟支援效果状态与自定义扩展没有照搬：本实现与 Ares 的 GenericWarhead 一样是同步发射。源码里更宽的管线不代表 VERA 现在已经实现了 AttachEffect/EMP。
- 目标掩码接受任何类型与阵营都符合条件的乘员。这与 Ares 在混合乘员格子里只取 `Cell.GetContent()` 的单一选择不同。进攻选择器使用 VERA 的稳定实体顺序；Ares 确切的建筑并列顺序与 RNG 抽取等价性尚未得到证明。

## 兼容边界

这不是通用的 Ares 兼容层，也不加载 Ares DLL。只有 VERA 共享战斗管线已经能表达的弹头行为可用。EMP、附着效果、涟漪、铁幕效果与永久心灵控制等 Ares 弹头扩展都不由本功能提供。自定义光标、额外的选择器策略以及对原版类型的 Ares 重定向仍是独立工作。共享的发射动画与音效使用表现层所有者，而不是这里的载荷。消耗充能的超级武器在此仍不受支持。

实现参考：

- [Ares GenericWarhead 文档](https://ares-developers.github.io/Ares-docs/new/superweapons/types/genericwarhead.html)
- [Ares GenericWarhead 激活](https://github.com/Ares-Developers/Ares/blob/master/src/Misc/SWTypes/GenericWarhead.cpp)
- [Ares 自动索敌](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Hooks.Targeting.cpp)

该实现结合了贡献者署名的移植、可得的 Ares 源码阅读与合成的 Rust 回归；它并不声称做过原生可执行文件比对或原版实机试玩。
