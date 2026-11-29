---
layout: default
title: "超级武器金钱.数量"
lang: zh-CN
---

# 超级武器金钱.数量 <a id="superweapon-moneyamount"></a>

[English](../ares-superweapon-money.md) · **简体中文** · [Deutsch](../de/ares-superweapon-money.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


发布 `ares.mix` 的游戏会在每个版本中读取并播放这些键 ([Ares](ares.md))；其他游戏保留原来的超级武器。

```ini
[SuperWeaponTypes]
0=PaidScan

[PaidScan]
Type=PsychicReveal
Action=PsychicReveal
IsPowered=no
RechargeTime=1
Money.Amount=-500
; EVA.InsufficientFunds=EVA_InsufficientFunds
```

现有的提供者或触发补助金仍然提供 House/Super 实例。单独注册一个部分并不能授予它。

## 起源和支持的行为 <a id="origin-and-supported-behavior"></a>

原始贡献者为 **baixiong443**，根据 VERA 的 GPLv3 提交。贡献者将早期的 ra2-mono `TryDeductSuperweaponCost`、命令预检、加载程序和测试代码确定为其来源。该捐助者存储库/修订版无法进行独立比较，因此这些出处和行为声明仍未得到验证。这不是导入的 Ares C++ 代码。

独立检查的[Ares cost contract](https://ares-developers.github.io/Ares-docs/new/superweapons/cost.html)将零定义为免费，负数定义为费用，正数定义为奖励。 VERA 实施单级动力合同，包括 GenericWarhead、UnitDelivery 和 HunterSeeker，以及下文所述的两级动力。它保留了现有的 House 钱包作为余额、支出和分数的唯一所有者：

- 零费用仍然需要非负可用余额用于本机 Ares 侧边栏和自动启动入场（`0x10034E2F`、`0x100382F2`）。当余额为负时，可以选择正奖励。排队的普通零成本启动保留其本机事件处理。
- 负金额使用现有的 Spend_Money 所有者。必须提供全额费用；不接受部分付款。签名钱包安全地无法承担最低签名 i32 金额，并且永远不会导致溢出。
- 正数使用 Add_Credits 及其现有的包装 i32 语义。奖励不会增加支出或分数。
- 在结算之前，准备情况、支持的配置、所需的建筑物和目标/有效负载准入。人工智能在目标搜索之前检查负担能力，并在任何输入延迟后重新检查当前钱包的最终命令。
- GenericWarhead、UnitDelivery 和 HunterSeeker 在成功激活后会结算一次，跟随 Ares `SWTypeExt::Launch` (`0x10032EEF..0x10032FF6`)。被拒绝的效果无需支付费用；普通就绪消耗仍然遵循ClickFire。 UnitDelivery 通过排队接受：后来提供商丢失、登陆受阻或保存/重载无法重复结算。
- 股票重定向权力保留现有的启动前结算路径；它们的激活成功边界仍然需要单独的端口。
- 所有者本地拒绝提示默认为固定 EVA 目录的`EVA_InsufficientFunds`，可以用已注册的提示替换，并且可以静音。未知的后来名称保留了先前解析的提示。处理后的 INI 历史记录在恢复后提供相同的结果。

源阅读器保留省略/空/不可解析的层值和显式零覆盖。 Ares整数语法是通过共享INI值所有者读取的；未声明格式错误输入溢出和 Ares 可执行算术等价。

## 客户端行为和状态 <a id="client-behavior-and-state"></a>

`SuperWeaponView.can_afford` 源自相同的钱包谓词，与本机准备情况、功率和费用无关。付费客串可用性会在会员重建之间刷新，无需授予、撤销或重新排序权力。在目标选择或直接启动之前，本地投入会重新检查负担能力；右键单击取消仍然可用。 `Action=None` 保留普通的无目标 (0, 0) 事件约定。

付费工具提示使用 VERA 的本地化货币格式化程序，并通过 i64 显示转换来转换最小整数。免费/奖励工具提示保留其仅名称行为。 VERA 的换行和未准备好的客串变暗、价格昂贵的客串与Ares的演示不同；没有声称像素级等效。

现有的钱包、超级标志和已处理的规则源具有持久性。两阶段超级实例还保留选择顺序和可选的一次性票证；没有余额重复。快照模式451拒绝较旧的位置记录而不是猜测丢失的字段。非零解析的货币设置参与配置哈希；默认零不添加新的哈希输入。源 INI 身份仍然正常散列。呈现拒绝事件是暂时的并且在保存/散列状态之外。

## 两级权力和其他限制 <a id="two-stage-powers-and-other-limits"></a>

承载货币的两阶段配置需要 `PreClick=yes` 源和 `PostClick=yes` 目标以及有效的 `PreDependent`。这保留了现有的本机映射：`PreDependent` 的类型/种类索引选择`[SuperWeaponTypes]` 中的条目。如果多个目的地匹配，注册命令将选择第一个匹配的对，其中任一定义上都有资金。畸形的半对和电荷漏极配置仍然被拒绝；清除超时空传送仪/扭曲的阶段标志不会将其非零货币设置转变为受支持的单阶段。源点击和目标点击都必须位于地图上。

Ares 的[Chronosphere flags](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/SWTypes/ChronoSphere.cpp#L14) 在来源选择时排除金钱，而其[launch owner](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Ext/SWType/Body.cpp#L469) 在最终激活时使用记住的来源设置。因此：

- 来源点击会检查当前的承受能力，但既不支付也不奖励。它记录了现有 Super 上的源/目标 ID 和单调递增序列。原生源准备就绪可能会在下次 House 更新时返回；重新选票只换票，不结算钱。格式良好的显式源请求会消耗其序列 ID，即使稍后准入拒绝它；只有重放水印会改变，金钱、费用或配对状态不会改变。稍后重试无法重复使用被拒绝的请求的 ID。
- 最终激活需要确切所有者的当前票据，重新检查来源可用性和当前钱包，并一次性结算**来源**金额。目标金额不是额外的费用或奖励：即使其目标具有非零设置，零金额源仍然免费。
- 无法承受或无效目标的最终点击会保留选择和源/对状态。没有部分付款；所有者本地资金提示使用来源设置。成功的最终激活会消耗门票，停用源动画并开始源充值。一次性源授权仅在此最终边界消耗，而不是在源选择或取消时消耗。
- 右键单击、更改指针模式/重新选择、另一个接受的电源、重置、提供商丢失、暂停和失败取消待定选择而不进行结算。过时的取消无法取消较新的序列。普通提供商检查保留现有的一次性/不可丢失触发豁免。
- 开始/完成/取消是显式附加的 VERA 命令变体，而不是对本机 SPECIAL_PLACE 字节的更改。甚至cancel-before-source-execution也是通过现有保存的命令队列进行排序的。伪造的、陈旧的、回放的、错误的所有者或未出票的付费目的地无法激活或解决它。
- 保存/加载保留待处理和消耗/取消的序列历史记录、源单元、一次性标志和排队命令。加载相同的较早保存会像往常一样创建较早的时间线；它不是一个交叉保存的反作弊账本。恢复会拒绝错误来源/所有者、缺失目的地、超出历史序列 ID 或一栋房子的多个待处理选择的门票。
- 脚本化配对启动同步使用相同的终结器。自动单击人工智能不会为配对力量发明目的地。

库存零成本对保持其原始准备状态、选择、命令形状和哈希流。添加的非默认状态仅针对付费工作流程进行哈希处理。这将关闭 [#2107](https://github.com/YuriPlanet/vera20k/issues/2107) 中描述的机制，并遵守下面的证据边界。

还排除：使用 `Money.Amount` 进行电荷消耗激活、报告的捐助者遗留的 SW.Money 别名/测试范围旁路和国家/地区限制。 `Money.DrainAmount`/`Money.DrainDelay`，公共消息和`SW.AlwaysGranted`在[common keys](ares-superweapon-common.md)中描述。

证据级别：公共 Ares 源建立标签/控制流引用；集中的 Rust 回归锻炼了 VERA 的生产读取器、钱包、命令、AI、客户端适配器和持久性。没有 Ares 可执行比较、全引擎奇偶校验声明或现场音频设备验收声明。
