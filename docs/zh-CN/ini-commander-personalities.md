---
layout: default
title: "冲突指挥官性格"
lang: zh-CN
---

# 冲突指挥官性格 <a id="skirmish-commander-personalities"></a>

[English](../ini-commander-personalities.md) · **简体中文** · [Deutsch](../de/ini-commander-personalities.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


“个性”是两个事物的组合：小规模战斗人工智能自身触发绘制的倾斜，以及一组简短的反馈条目，这些条目通过雷达电影窗口播放，就像战役传输的方式一样。数据模型仿照《红警3》的`AIPersonalityDefinition`（RA3 MOD SDK中的`Schemas/xsd/SkirmishAI/AssetTypeAIPersonalityDefinition.xsd`）；这些片段是 RA3 的头像重新编码为 RA2 的 Bink 格式。

这是一个产品扩展。 gamemd 既没有个性，也没有这些视频，因此这里没有引用本机地址：它提供的唯一本机路径是它投影到的路径（`draw_ai_trigger`、团队计时器、`House+0x565C`）。

**分配是选择加入的。** 没有任何请求的房子保留`personality = None`，并且每个消费者都采用其本地分支：没有触发器被拒绝或重新加权，没有团队延迟被缩放，没有剪辑播放。零售数据——根本没有`[AIPersonalities]`——没有受到影响。

## 登记处 <a id="registry"></a>

```ini
[AIPersonalities]
0=Warren
1=Oleg
```

`N=Name` 命名 `[Name]` 部分，这些部分是个性。索引是保存文件存储的标识，因此追加是安全的，而重新排序则不然。没有部分的名称会发出警告并被跳过。

## 一个人的性格 <a id="one-personality"></a>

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

|关键|价值|默认 |它有什么作用 |
|---|---|---|---|
| `Country=` | `[Countries]` 键，逗号或空格分隔，任意大小写；每个国家/地区`*` 或`All` | 缺席=每个国家 | 哪些国家/地区可以以`rules.ini` 的`Owner=` 粒度提供此个性。精确的键匹配：没有侧面扩展，没有`ParentCountry=`继承，所以mod以自己的名字添加的国家就可以了。不支持`Side=`：它重申了`[Countries]`键已经说过的内容，并且仍然写入它的部分将被忽略并发出警告，而不是默默地重新解释。 |
| `DisplayName=` | CSF 密钥或纯文本 (256) | 无 | 对于选择器。模拟从不读取它。 |
| `DisplayDesc=` | CSF 密钥或纯文本 (1024) | 无 | 选择器的一行描述。切勿通过模拟来读取。 |
| `TriggerDeny=` | `[AITriggerTypes]` 键，逗号或空格分隔 | 空 | 这些触发因素为这座房子留下了吸引力：从未建成，从未被计算在内。 |
| `TriggerWeight.<id>=` | 百分比，`0..65535` | `100` | 该触发器的重量为`native * percent / 100`。 |
| `TriggerRatio=` | `0..100` | `100` | 房子的`+0x565C`起始值：团队创建通行证选择触发的频率。低=耐心。地图的 `RatioAITriggerTeam=` 和触发器操作 76 仍然会覆盖它。 |
| `TeamDelayPercent=` | `1..1000` | `100` | 为这所房子缩放`[General] TeamDelays=`。低于 100 次冲刺，高于 100 次则累积。 `175 * HouseIndex` 相位交错未缩放，因此房屋仍然不会在一帧上全部重新启动。 |

超出范围的值会发出一次警告并回退到默认值，而不是默默地被限制。 `TeamDelayPercent` 永远不会产生低于一帧的延迟，因为零帧重新启动会让一个房子在每次通过时创建一个团队。

### `TriggerWeight.<id>`需要真正的钥匙 <a id="c36-needs-the-real-key"></a>

`<id>` 是 `[AITriggerTypes]` 中的**节键**，行开头的十六进制标识 — `0CA2F7C0-G`，或者数据中没有后缀的裸十六进制字符串。它*不是*触发器的`Name=` (`Allied Anti-Nuke 1`)，也不是单位名称。

- 前缀作为整体进行不区分大小写的匹配（`TriggerWeight.`、`triggerweight.`、`TRIGGERWEIGHT.` 都可以），但点后面必须紧跟键：空格成为键的一部分并且不匹配任何内容。
- 与未加载的触发器匹配的键不会执行任何操作。将触发器的 `Name=` 放在同一行的注释中 - 这就是注释的用途。
- `5000`是选择器的“清除候选列表”哨兵。它标记优先级而不是大小，因此不应用百分比。
- `0` 是软禁用：触发器保留在表中但永远不会获胜。使用 `TriggerDeny=` 将其彻底删除。

### 反馈条目 <a id="feedback-entries"></a>

`Entry<N>.*` 是一个剪辑请求，按 `N` 分组并按升序读取。

|关键|价值|默认 |
|---|---|---|
| `EntryN.Key=` | 以下六个事件之一 | 必需 — 没有它的条目无法触发 |
| `EntryN.Video=` | `[Videos]` 密钥，例如`AWAGR1` | 无（该条目不能播放任何内容） |
| `EntryN.To=` | `ALLIES`、`ENEMIES`、`NEUTRAL`，与逗号或空格组合 | `ALL` |
| `EntryN.Timeout=` | 同一条目可能再次触发之前的秒数；负值或不存在表示没有限制 | 没有限制 |

`EntryN.Text=` 尚未读取：剪辑的行来自电影字幕表（`subtitlemd.txt`、`BeginMovie <clip>` ... `EndMovie`），与战役传输完全相同。

## 六个时刻 <a id="the-six-moments"></a>

|活动 |何时触发 |发言者 |
|---|---|---|
| `StartGame` | 比赛开始 | 一个朋友 |
| `InTrouble` | `TroubleBuildingsLost=` 房屋的建筑数量低于其最高水平 | 一个朋友 |
| `FirstSeen` | 房屋的一个单元、结构或飞机首先位于本地玩家可以看到的单元格中 | 对手 |
| `DefeatedLocalPlayer` | 这所房子击败了当地玩家 | 对手 |
| `DefeatedByLocalPlayer` | 当地玩家摧毁了这座房子 | 谁输了 |
| `Lost` | 这房子被别人淘汰了 | 谁输了 |

六个中的两个是朋友的——开场问候和呼救——还有两个是对手的。两条失败线属于谁输了，所以双方都可以说。

这种分裂是一个门，而不是一种偏好：无论数据如何，关系不匹配的时刻根本不会播放。 `EntryN.To=` 是其上的第二个每行过滤器，因此错误归档的条目只能花费一行。 **双方之间没有任何东西借用** — 没有 `StartGame` 关系线的对手会保持沉默，因为敌人用朋友的声音向你打招呼，或者恳求你帮忙，会被视为错误。

## 开关 <a id="switches"></a>

```ini
[CommanderFeedback]
Enabled=yes
Personalities=yes
TroubleBuildingsLost=1
TroubleQuiet=180
Assign.Computer1=Warren
```

|关键|默认 |效果|
|---|---|---|
| `Enabled=` | `yes` | `no` 不播放任何剪辑。每个计算机公司都保持其个性，因此其`TriggerDeny=` / `TriggerWeight.` / 节奏倾斜。 |
| `Personalities=` | `yes` | `no` 根本没有赋予房子任何个性：零售的人工智能，未受影响的重量，没有夹子。这就是带有预设AI（塔防、脚本任务）的地图想要的。 |
| `TroubleBuildingsLost=` | `1` | 在 `InTrouble` 火灾之前，房屋必须从其自身的高水位线中消失。至少 1。 |
| `TroubleQuiet=` | `180` | 在 `InTrouble` 片段后默哀数秒，其条目名称不为`Timeout=`。 |
| `Assign.<house>=` | 无 | 为一个启动槽指定个性 — `Computer1`…`ComputerN`，与启动日志打印的名称相同。测试接缝直到选择器存在；插槽自己的 `commander` 字段的排名高于它。 |

玩家还在“选项”的“游戏”页面上有“指挥官剪辑”框（`[VERA] CommanderFeedback=`，默认打开），它可以在不触及数据的情况下使剪辑静音。这只是展示：个性及其策略倾斜仍然存在。它可以在小冲突期间发生变化（在线比赛的菜单将其遗漏，因为那里没有播放任何剪辑）：未勾选时，指挥官会继续观看并花费他们所看到的未说的内容，因此再次勾选它时不会回放从关闭时起的问候、嘲讽或失败。

对一所房子说“没有指挥官”的方法：`Assign.Computer2=none`（也`off`或`silent`），或保守的个性`Standard` - 没有剪辑，没有倾斜，零售的人工智能。 `Standard`从来不是通过抽签来发放的；它的存在就是为了被命名。

## 正在验证 <a id="verifying"></a>

启动，每个规则加载一行：

```
AIPersonalities: 6 loaded (6 with Country=, 0 any country), 0 with strategy entries
```

`0 with strategy entries`意味着没有个性写`TriggerDeny=` / `TriggerWeight.` /非默认`TriggerRatio=`或`TeamDelayPercent=`：策略一半是存在的但中立的，并且AI抽签是原生的。

一旦场景构建完成，每场比赛：

```
Commander feedback active: 6 personalities, 3 computer houses with a commander; local=Americans; speakers: Computer1 (Warren, ally), Computer2 (Oleg, enemy) …
```

`0 computer houses with a commander` 和 `Personalities=yes` 意味着没有任何请求——这是默认状态，不是错误。添加 `Assign.` 行。

每个播放的剪辑都会记录自己的行：

```
Commander feedback: AWAGR1.BIK for Computer1 (Warren, ally, StartGame)
```

## 这不做什么 <a id="what-this-does-not-do"></a>

- 还没有选择器 UI。 `NormalizedSkirmishSlot::commander` 和 `PersonalityCatalog::candidates_for` 是接缝：第一个采用名称，第二个列出给定国家/地区可能提供的服务。
- `Country=` 是对抽签可能提供的内容的过滤器，而不是对明确选择的限制：即使国家/地区未列出，也会分配地图、测试或未来选择器请求的名称，并带有警告。
- 屏幕和保存文件将个性作为其注册表索引。在`[AIPersonalities]` 中间插入个性会重新编号其余部分。
