---
layout: default
title: "Ares通用弹头"
lang: zh-CN
---

# Ares通用弹头 <a id="ares-genericwarhead"></a>

[English](../ares-generic-warhead.md) · **简体中文** · [Deutsch](../de/ares-generic-warhead.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


搭载 `ares.mix` 的游戏会在每个版本中读取并播放这些键 ([Ares](ares.md))；其他游戏保留原来的超级武器。

VERA 支持初始的、INI 选择的 `Type=GenericWarhead` 实现。它会在选定单元引爆现有弹头，而不会产生射弹。库存超级武器类型保持其现有行为。

```ini
[SuperWeaponTypes]
; Use the next available list entry in your mod.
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

该建筑物还必须是正常的、已注册的 BuildingType。如果其第一个插槽已提供另一种超级武器，请使用其`SuperWeapon2`插槽。为您的模组提供正常的艺术/客串资源。

## 支持的行为 <a id="supported-behavior"></a>

- `SW.Warhead` 通过有序规则类型注册表进行解析。它可能是该弹头的唯一参考。后面的层保留省略的引用，可以使用 `none` 清除它。
- `SW.Damage` 是有符号整数，默认为零。没有隐含的武器或默认弹头。缺失/无效的弹头在不消耗装药的情况下拒绝发射。
- 伤害使用现有的区域伤害所有者，包括诗句、CellSpread、伤害接收者、所有权归属和破坏后果。撞击发生在目标单元中心，即桥面（如果存在）。共享伤害动画和战斗灯所有者追击伤害。
- 所有者建筑命令中第一个提供该超级武器并满足其配置范围的活动建筑是伤害源。它的`DamageSelf`控制它是否会损坏自己。如果不存在符合条件的建筑物（例如，触发授予的超级武器），则射击室仍会受到伤害。
- 正常的授予、指挥调度、充电、一次性消耗和保存都使用现有的超级武器实例。没有引入平行超级武器状态。与Ares的新类型动作一样，该类型使用默认的攻击光标（接受`Action=Custom`）；用户`PreClick`、`PostClick` 和`PreDependent` 标签无法将其变成双击超级武器。
- `SW.AITargeting=Offensive` 是处理程序默认值，在类型的第一个规则传递时设置一次，因此仅在后面的层中成为 GenericWarhead 的类型会保留其存储的第一个 `Type` 处理程序的模式。目标、约束、手动/自动掩码和范围属于通用 SWType 元数据，与 `Type=UnitDelivery` 和 `Type=HunterSeeker` 共享；它们在有效负载中不会重复。
- `SW.UseAITargeting=yes` 使左键单击队列成为自动选择器，而不是输入目标光标。不会根据不同的手动掩码再次检查选择器的结果。脚本启动保留其显式单元格。
- `SW.AutoFire=yes` 还启用了人屋策略挂钩。 `SW.ManualFire` 仅在启用自动射击时限制客串。后台 AI 故障不会产生本地拒绝消息。
- `SW.Designators`/`SW.Inhibitors` 按构造顺序解析现有类别不同的​​技术类型。 `SW.AnyDesignator`/`SW.AnyInhibitor` 使用相同的收集器。 `DesignatorRange`/`InhibitorRange` 是可为空的整数覆盖；省略使用 Sight，无效的后续值保留较早的覆盖。
- `Message.InsufficientFunds` 和`Message.CannotFire` 使用现有的CSF、消息列表、颜色、过期和插入声音所有者。 `Message.FirerColor` 和 `Message.Color` 选择样式。准备工作先于资金，然后是 UseAI 限制；失败的排队 UseAI 选择器也会警告其所属玩家。

共享解析器可识别已安装的 Ares 表的 21 种模式名称。这并不是说每个选择器都已实现：Stealth、Base、MultiMissile、EnemyBase 和 LightningRandom 仍然拒绝选择。二级防守首选单元作家也正在等待中。库存重定向的超级武器保留其现有调度，直到其 Ares 依赖项被移植。生产路径重点关注 PsychicDominator 选择，包括第一最大联系、指定/禁止和排队拒绝。

## 港口来源 <a id="port-provenance"></a>

最初的实现和报告的 ra2-mono 端口由 **baixiong443** 完成。贡献者将早期来源标识为 `src/Ra2.Logic/Domains/SupportSuperweapons/SuperweaponTargetPreflight.cs`，在 ra2-mono commit `299548d1` 处使用 SHA-256 `CEF5E67CE6EE0B8D09CEB193D474A5C23F36CDBA619249D791DD262C99ECF4D7`，并在 VERA 的 GPLv3 下贡献了此更改。该捐助者储存库在审查期间不可用；其内容、哈希值和历史记录尚未经过独立验证。下面的映射记录了贡献者的归属。审查使用了提交的 Rust、其生产消费者和可用的官方 Ares 来源。

| ra2-mono 源 |锈适应|
| --- | --- |
| `TryParseTargetMask`, `TryParseHouseMask` | Replaced by Ares's own readers (`0x10034430`, `0x100341D0`): `TargetMask::read_ares`, `HouseMask::read_ares` |
| `Evaluate` 及其输入/结果类型 | `evaluate_target`;相同顺序的地形/内容/房屋/寿衣/范围门，输入拒绝原因 |
| `ResolveSuperweaponLaunchSites` | VERA保留房屋建筑清单和共享运行状态查询；没有复制 OOP/ECS 桥 |
| `EvaluateSuperweaponTargetPreflight` | 只读占用、联盟和雾观测；同一扇门服务于光标、命令和人工智能 |
| `TryQueueSupportWarheadSuperweapon` | 现有 VERA 同步区域损坏所有者、有效负载验证和源头归属 |
| GenericWarhead 房屋过滤器回归 | 普通 HP 伤害替代 ra2-mono 的 AttachEffect 观察；目标要求永远不会取代弹头过滤器 |

有意的边界/适应：

- 通用策略针对 GenericWarhead、UnitDelivery 和 HunterSeeker 执行。自动需求保持独立于手动需求，并采用所选本机定位模式的默认值；库存派发保持独立。
- 支持`SW.RequiresTarget`、`SW.RequiresHouse`、`SW.AIRequiresTarget`、`SW.AIRequiresHouse`、`SW.FireIntoShroud`、`SW.RangeMinimum` 和`SW.RangeMaximum`。这四个掩码仅采用 Ares 的逗号分隔名称 (`land`, `water`, `empty`, `infantry`, `units`, `buildings`, `all`, `none`; `owner`, `allies`, `enemies`, `team`, `trump`、`others`、`all`、`none`)，逗号周围没有空格。未知的名称会保留早期规则层的值，如Ares (Ares)。范围限制包括在内；负限制被禁用。丢失/不活动的启动器无法满足配置的范围。
- SWType 元数据使用共享的 Ares 值读取器，在读取失败后保留 binary64 范围和早期值。非有限或反向范围将被拒绝。查询使用隔离的本机单元回退状态，因此悬停无法更改权威共享虚拟对象。
- 纯内核保留来自源的每个启动器范围覆盖，但 GenericWarhead 没有每个启动器覆盖生成器。 EMPulse 武器射程后备、测试射程合成发射器和其他Ares可用性规则未移植到此 PR 中。启动站点使用 VERA 现有的提供商所有者，包括本机 `AuxBuilding` 先决条件。
- ra2-mono 的延迟支持效果状态和自定义扩展不会被复制：此启动与 Ares GenericWarhead 中一样是同步的。消息来源更广泛的管道并不是声称 VERA 现在实现了 AttachEffect/EMP。

- 目标面罩接受类型和房屋均符合条件的任何居住者。这与Ares在混合居住单元中的单一 `Cell.GetContent()` 选择不同。进攻选择器使用VERA的稳定实体顺序；确切的Ares建造平局顺序和 RNG 平局等价性尚未得到证实。

## 兼容边界 <a id="compatibility-boundary"></a>

这不是一般的 Ares 兼容性，并且不会加载 Ares DLL。只有 VERA 共享战斗管道已经代表的弹头行为可用。此功能未添加Ares弹头扩展，例如 EMP、附加效果、涟漪、铁幕效果和永久精神控制。自定义光标、额外的选择器策略和库存类型 Ares 重定向仍然是单独的工作。共享启动动画/声音使用演示文稿所有者而不是此有效负载。电荷消耗超级武器在这里仍然不受支持。

实施参考：

- [Ares GenericWarhead documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/types/genericwarhead.html)
- [Ares GenericWarhead activation](https://github.com/Ares-Developers/Ares/blob/master/src/Misc/SWTypes/GenericWarhead.cpp)
- [Ares automatic targeting](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Hooks.Targeting.cpp)

该实现结合了贡献者归因的端口、可用的 Ares 源代码阅读和综合 Rust 回归；它不要求进行本机可执行文件比较或零售游戏测试。
