---
layout: default
title: "遭遇战指挥官性格"
lang: zh-CN
---

# 遭遇战指挥官性格

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

“性格”是一个命名组合，包含两部分：对遭遇战 AI 自身触发抽取的偏向，以及一组简短的反馈条目——它们像战役通讯那样，通过雷达影片窗口播放。数据模型参照《红色警戒 3》的 `AIPersonalityDefinition`（RA3 MOD SDK 中的 `Schemas/xsd/SkirmishAI/AssetTypeAIPersonalityDefinition.xsd`）；片段是 RA3 的真人头像重编码为 RA2 的 Bink 格式。

这是产品扩展。gamemd 既没有性格，也没有这些视频，所以本页不引用原生地址：它接入的原生路径只有它所投影的那几条（`draw_ai_trigger`、队伍计时器、`House+0x565C`）。

**分配默认关闭。** 没有任何请求的阵营保持 `personality = None`，每个消费方都走原生分支：不拒绝也不重新加权任何触发，不缩放队伍延迟，不播放任何片段。原版数据——根本没有 `[AIPersonalities]`——不受影响。

## 注册表

```ini
[AIPersonalities]
0=Warren
1=Oleg
```

`N=Name` 指定哪些 `[Name]` 节是性格。索引是存档文件保存的标识，所以追加安全、重排不安全。名称没有对应节时会警告并跳过。

## 单个性格

```ini
[Warren]
Country=Americans,British,French,Germans,Alliance
DisplayName=Personality:Warren
DisplayDesc=Personality:Warren:Desc

TriggerDeny=0CA2F7C0-G
TriggerWeight.0CA2F7C0-G=150
TriggerRatio=90
TeamDelayPercent=110

Entry0.Key=StartGame
Entry0.Video=AWAGR1
Entry0.To=ALLIES
Entry1.Key=FirstSeen
Entry1.Video=AWATG1
Entry1.To=ENEMIES
Entry1.Timeout=9999999
```

| 键 | 取值 | 默认 | 作用 |
|---|---|---|---|
| `Country=` | `[Countries]` 的键，逗号或空格分隔，不区分大小写；`*` 或 `All` 表示所有国家 | 缺省 = 所有国家 | 哪些国家可以抽到此性格，粒度与 `rules.ini` 的 `Owner=` 相同。精确匹配键名：不做阵营展开，不继承 `ParentCountry=`，所以 mod 用自己名字新增的国家也能直接用。不支持 `Side=`：它只是重复 `[Countries]` 键已经说明的内容，仍写它的节会被忽略并警告，而不是悄悄重新解释。 |
| `DisplayName=` | CSF 键或纯文本（256） | 无 | 供选择器使用。模拟从不读取。 |
| `DisplayDesc=` | CSF 键或纯文本（1024） | 无 | 供选择器使用的一行说明。模拟从不读取。 |
| `TriggerDeny=` | `[AITriggerTypes]` 的键，逗号或空格分隔 | 空 | 这些触发退出该阵营的抽取：从不建造，也不计入。 |
| `TriggerWeight.<id>=` | 百分比，`0..65535` | `100` | 该触发的权重为 `native * percent / 100`。 |
| `TriggerRatio=` | `0..100` | `100` | 阵营 `+0x565C` 的起始值：队伍创建趟有多大概率去选触发。低 = 更有耐心。地图的 `RatioAITriggerTeam=` 与触发操作码 76 仍会覆盖它。 |
| `TeamDelayPercent=` | `1..1000` | `100` | 为该阵营缩放 `[General] TeamDelays=`；玩 [VERA AI](vera-ai.md) 时则缩放它自己的 `TeamDelays=`。低于 100 更急，高于 100 更蓄。`175 * HouseIndex` 的阶段错开不缩放，因此各阵营仍不会在同一帧一起重启。 |

越界值会警告一次并回退默认值，而不是悄悄钳制。`TeamDelayPercent` 不会产生低于一帧的延迟，因为零帧重启会让阵营每一趟都造一队。

### `TriggerWeight.<id>` 需要真正的键

`<id>` 是 `[AITriggerTypes]` 里的**节键**，即行首的十六进制标识——`0CA2F7C0-G`，或没有后缀的数据里的裸十六进制串。它*不是*触发的 `Name=`（`Allied Anti-Nuke 1`），也不是单位名。

- 前缀整体不区分大小写匹配（`TriggerWeight.`、`triggerweight.`、`TRIGGERWEIGHT.` 都行），但点号后必须紧跟键：空格会成为键的一部分，匹配不到任何东西。
- 匹配不到已加载触发的键什么也不做。把触发的 `Name=` 写在同一行注释里——注释就是干这个的。
- `5000` 是选择器的“清空候选列表”哨兵值。它标记优先级而非大小，所以不对它应用百分比。
- `0` 是软禁用：触发仍留在表里，但永远不会胜出。要彻底移除请用 `TriggerDeny=`。

### 反馈条目

`Entry<N>.*` 是一次片段请求，按 `N` 分组、按升序读取。

| 键 | 取值 | 默认 |
|---|---|---|
| `EntryN.Key=` | 下列六个事件之一 | 必需——没有它的条目无法触发 |
| `EntryN.Video=` | `[Videos]` 键，如 `AWAGR1` | 无（该条目播不了任何东西） |
| `EntryN.To=` | `ALLIES`、`ENEMIES`、`NEUTRAL`，用逗号或空格组合 | `ALL` |
| `EntryN.Timeout=` | 同一条目可再次触发前的秒数；负值或缺省表示不限 | 不限 |

`EntryN.Text=` 尚未读取：片段台词来自影片字幕表（`subtitlemd.txt`，`BeginMovie <clip>` … `EndMovie`），与战役通讯完全一样。

## 六个时刻

| 事件 | 触发时机 | 由谁说 |
|---|---|---|
| `StartGame` | 对局开始 | 友方 |
| `InTrouble` | 阵营的建筑数比自身最高水位低 `TroubleBuildingsLost=` | 友方 |
| `FirstSeen` | 阵营的单位、建筑或飞机首次站到本地玩家可见的单元格 | 敌方 |
| `DefeatedLocalPlayer` | 该阵营击败了本地玩家 | 敌方 |
| `DefeatedByLocalPlayer` | 本地玩家摧毁了该阵营 | 失利方 |
| `Lost` | 该阵营被其他任何人消灭 | 失利方 |

六者中两个属于友方——开场问候与求援——两个属于敌方。两条失败台词属于失利方，所以双方都可能说。

这一划分是硬门槛，不是偏好：关系不匹配的时刻无论数据怎么写都不会播放。`EntryN.To=` 是其上的第二道逐条过滤，所以放错位置的条目最多只会浪费一句。**两侧之间不借用任何内容**——敌方若没有与其关系匹配的 `StartGame` 台词就保持沉默，因为敌人用友方的声音向你问候，或向你求援，看起来就是 bug。

## 开关

```ini
[CommanderFeedback]
Enabled=yes
Personalities=yes
TroubleBuildingsLost=1
TroubleQuiet=180
Assign.Computer1=Warren
```

| 键 | 默认 | 作用 |
|---|---|---|
| `Enabled=` | `yes` | `no` 不播放任何片段。每个电脑阵营仍保留其性格，因此保留 `TriggerDeny=`/`TriggerWeight.`/节奏偏向。 |
| `Personalities=` | `yes` | `no` 不给任何阵营分配性格：原版 AI，权重不动，无片段。带预设 AI 的地图（塔防、脚本任务）要的就是这个。 |
| `TroubleBuildingsLost=` | `1` | 阵营从自身最高水位起必须损失多少建筑才触发 `InTrouble`。最小 1。 |
| `TroubleQuiet=` | `180` | `InTrouble` 片段之后，若该条目未写 `Timeout=`，静默多少秒。 |
| `Assign.<house>=` | 无 | 为一个启动槽位指定性格——`Computer1`…`ComputerN`，与启动日志打印的名称相同。在选择器出现之前这是测试接缝；槽位自身的 `commander` 字段优先于它。 |

玩家还可以在选项的“游戏”页勾选“指挥官片段”复选框（`[VERA] CommanderFeedback=`，默认开），它只静音片段而不动数据。它只影响表现层：性格及其策略偏向都还在。它可以在遭遇战中途改变（联机对局的菜单不提供它，因为那里不播放片段）：取消勾选后，指挥官仍继续观察，并把他们看到的东西留到以后再说，所以再次勾选不会补播关闭期间错过的问候、嘲讽或失败。

为某个阵营表达“没有指挥官”的方式：`Assign.Computer2=none`（也可写 `off` 或 `silent`），或使用保留性格 `Standard`——无片段、无偏向、原版 AI。`Standard` 从不通过抽取发放；它的存在只是为了被指名。

## 验证方式

启动时，每次规则加载一行：

```
AIPersonalities: 6 loaded (6 with Country=, 0 any country), 0 with strategy entries
```

`0 with strategy entries` 表示没有任何性格写 `TriggerDeny=`/`TriggerWeight.`/非默认的 `TriggerRatio=` 或 `TeamDelayPercent=`：策略那一半存在但中立，AI 抽取是原生的。

每场比赛在场景构建后输出一次：

```
Commander feedback active: 6 personalities, 3 computer houses with a commander; local=Americans; speakers: Computer1 (Warren, ally), Computer2 (Oleg, enemy) …
```

`Personalities=yes` 时出现 `0 computer houses with a commander` 表示没有任何请求——这是默认状态，不是错误。加一行 `Assign.` 即可。

每个播放的片段都会记录自己的行：

```
Commander feedback: AWAGR1.BIK for Computer1 (Warren, ally, StartGame)
```

## 本页不涵盖的内容

- 还没有选择器 UI。`NormalizedSkirmishSlot::commander` 与 `PersonalityCatalog::candidates_for` 是接缝：前者接收名称，后者列出某个国家可以被提供哪些性格。
- `Country=` 只是抽取可提供范围的过滤器，不限制显式选择：地图、测试或未来的选择器请求的名称即使国家未列出也会被分配，并给出警告。
- 界面与存档都按注册表索引保存性格。在 `[AIPersonalities]` 中间插入一个性格会给后面的全部重新编号。
