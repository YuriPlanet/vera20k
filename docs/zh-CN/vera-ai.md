---
layout: default
title: "VERA AI"
lang: zh-CN
---

# VERA AI

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

遭遇战或联机对局中的电脑玩家玩 VERA AI：原版游戏的 AI，但在它读取的部分规则键上采用 VERA 自己的值。它更频繁地派出队伍、修建更多基地防御、更早维修、更常发现正在开火的幻影坦克，并在有余钱时修建更多战车工厂。在新对局中，冷酷 VERA 指挥官与使用同一国家的玩家拥有相同的初始资金、出售退款、战斗属性和生产限制，并额外获得 1 座虚拟矿石精炼器（`VirtualPurifiers=1`，在原版 `PurifierBonus=.25` 下矿石与宝石收益 +25%，原版冷酷 AI 为 4 座）。

VERA AI 是 VERA 的改进，也是默认值。原版游戏的 AI 只差一个开关。

## 谁在玩它

- 遭遇战或网络对局的每个电脑席位，所有难度。
- 不是人类玩家、战役任务或地图自带的阵营：它们玩原版游戏的 AI。
- 不是自带规则（`rulesmd.ini`）的 mod 游戏中的电脑。那些规则设定 mod 自己的 AI 键，因此其电脑玩原版游戏的 AI，除非设置 `[General] VeraAI=yes`。不带规则的 mod（例如地图包或新美术）玩原版游戏规则与 VERA AI。

## 关闭它

- **选项、游戏选项、原版 AI**（VERA.INI 中的 `[VERA] OriginalAI=yes`）：下一场离线对局的电脑（包括启动器的单人游戏）玩原版游戏的 AI。在线房间与启动器的网络对局忽略该框，因此那里的每位玩家都遇到 VERA AI，房间也没有新内容需要协商。启动器探针的规则摘要会略去该框，如同略去建筑生产队列，因此检查它（`ExpectedRulesDigest`）的单人启动在任一开启时都会被拒，并给出原因。
- **`[General] VeraAI=no`**（在 mod 的 `rulesmd.ini` 或地图中）为该局每个电脑关闭 VERA AI，联机亦然。原版 AI 框会把该键写入每个离线场景起始的规则。

```ini
[General]
VeraAI=no   ; 默认 yes
```

## 它改了什么

下文每个键都是原版 AI 本就读取的规则键。玩 VERA AI 的电脑改读 VERA 的值；其余都是原版游戏的 AI 与对局规则。这些值内建在游戏中（`src/rules/vera_ai.ini`）；mod 或地图不会改动它们。列表与规则自身的列表一样，最难在前：冷酷、中等、简单。原版把 `TeamDelays=` 按简单在前写入，难度表按冷酷在前读取；`RepairDelay=` 来自各难度段，`SetDifficulty`（`0x4F6EC0`）把 `[Easy]` 段的值给冷酷、`[Difficult]` 段的值给简单。表中“原版”列按冷酷、中等、简单的实际取值列出。

| 键 | VERA AI | 原版 | 它决定什么 |
| --- | --- | --- | --- |
| `TeamDelays=` | 900,1500,3000 | 2000,2500,3500 | 两次队伍创建检查之间的帧数，即队伍出动的频率。首次检查仍会加上阵营相位，每阵营 175 帧。 |
| `TotalAITeamCap=` | 45,35,30 | 30,30,30 | 该阵营同时运作的队伍上限。 |
| `AlliedBaseDefenseCounts=` | 30,22,6 | 25,20,6 | 盟军基地计划插入的防御节点数。 |
| `SovietBaseDefenseCounts=` | 30,24,6 | 25,22,6 | 苏联的同一项。 |
| `ThirdBaseDefenseCounts=` | 30,24,6 | 25,22,6 | 尤里的同一项。 |
| `RepairDelay=` | .01,.015,.05 | .02,.02,.05 | 受损建筑等待多少分钟，阵营才再次决定维修。原版在每个难度段各有一个值。 |
| `AISuperDefenseProbability=` | 100,80,25 | 90,50,10 | 有超级武器瞄准其基地时架起力场盾的百分比几率。 |
| `DisabledDisguiseDetectionPercent=` | 40,15,5 | 15,5,2 | 其单位看穿刚开过火的幻影坦克的百分比几率。 |
| `AIAutoDeployFrameDelay=` | 5,15,60 | 15,25,100 | 其守卫步兵在部署前等待的帧数。 |

VERA AI 还从其文件读取 `MinimumAIDefensiveTeams=` 与 `MaximumAIDefensiveTeams=`，并把它们保持在对局的值上：原版的 1 与 2 在正面对抗中，比留更少或更多队伍守家表现更好。基地防御数量也会取代一方在 Ares 中的 `AI.BaseDefenseCounts=`。指挥官个性的 `TeamDelayPercent=`（[指挥官个性](ini-commander-personalities.md)）会缩放 VERA AI 的 `TeamDelays=`，`AIMassTeamPhase=`（[大队列阶段](../en/ai-mass-team-phase.md)）则像包裹原版那样包裹它的阶段。

### 更多战车工厂

原版游戏的 AI 建一座战车工厂。VERA AI 电脑在有钱花不出去时会建更多：当它持有 `ExtraFactoryCredits=` 且计划中的每座战车工厂都已建成，它会把再建一座作为下一个建筑，直至 `WarFactoryCounts=`（含第一座）。冷酷 VERA 指挥官和玩家一样，一次只能生产一辆战车。额外的工厂按 `MultipleFactory=` 缩短建造时间。按原版规则，两座工厂生产一辆坦克所需的时间为一座的 80%，三座则为 64%。数量随对局而定：富裕地图或初始资金更多的电脑会建更多，缺钱的则不建。被摧毁的会像任何计划建筑一样重建。只有冷酷电脑建额外战车工厂；中等与简单保留原版的一座。

| 键 | VERA AI | 它决定什么 |
| --- | --- | --- |
| `ExtraFactoryCredits=` | 5000,5000,5000 | 它在计划再建一座战车工厂前持有的资金。 |
| `WarFactoryCounts=` | 3,1,1 | 它计划的最多战车工厂数，含第一座。 |

这两个键是 VERA AI 自己的；原版游戏的 AI 都不读。电脑不会计划它不能建的战车工厂：不超过玩家的建造上限（`BuildLimit=`），也不缺前置条件，因为一座不能建的计划建筑会卡住其基地。找不到位置的一座会在计划末尾等待，基地其余部分仍会建起，而在它等待期间不会再计划别的。

下列测试使用可并行生产战车的旧版小队 AI。这些值是在无头 VERA AI 对原版 AI 的对局（见下）中以冷酷难度调校的，双方同一国家。在九张双人地图上，每张都从两个席位分别以苏联、盟军和尤里进行，VERA AI 在尚未建额外战车工厂时 54 局胜 16，原版 AI 胜 8；建了之后为 22 比 4。在随后 60,000 帧仍未分出胜负的 28 局中（其中一半为盟军），VERA AI 在 24 局领先。在另外六张地图（GoldSt、Kaliforn、PowdrKeg、Transylv、Tsunami 与 IsleLand）上，额外战车工厂把它从 5 胜 3 负提升到 12 胜 3 负。最多三座战车工厂优于四座。

## 存档、回放与联机

存档保留每台电脑所玩的 AI。使用第一版自适应指挥官的存档和回放会保留当时的经济、战斗和生产规则。VERA AI 之前的存档会把其电脑加载为原版 AI，即它们当时所玩的 AI。回放保留玩家的规则，其中包括原版 AI 框，因此会按记录重放该 AI。VERA AI 之前、含电脑的遭遇战或联机回放在开始时会被拒绝，因为其电脑玩的是原版 AI。

VERA AI 不改变游戏、大厅与中继之间的任何消息。在线房间的每位玩家运行同一构建（不同构建加入时会被拒），因此所有人玩同样的电脑。mod 或地图的 `VeraAI=` 属于其规则，由规则检查比较。

## 正面对局

`sim-bench` 无头运行整场遭遇战，可以让一个 AI 对阵另一个：

```sh
python -m tools.cargo_run -- run --profile fast -p vera20k-core --bin sim-bench -- \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty hard --country Russia --original-ai 2 --seed 1 --ticks 60000
```

`--original-ai 2` 让 `Computer2` 成为原版 AI，另一台电脑为 VERA AI。`--watchers 1` 让对局在一方被击败时结束，并输出一行 `match decided`，点名胜者的 AI。每次运行以每台电脑一行 `computer` 结束：剩余什么、花费与建造了什么、损失了什么。每张地图与种子都要交换席位（`--original-ai 1`）跑两次，因为起始位置本身就可能决定胜负。

## 代码

- `src/rules/vera_ai.rs`：`AiProfile`、内建值（`VeraAiRules`）与 `AiRules`，后者把其阵营读取的列表交给每个 AI 消费者。
- `HouseState::play_ai_profile`：遭遇战启动（`populate_launch_houses`）在 `SetDifficulty`（`0x4F6EC0`）之后为每台电脑设置一次 AI，并按 VERA AI 的值重新设定其首次队伍检查与 `RepairDelay`。
- 消费者：队伍创建（`ai_team_creation.rs`）、基地计划（`base_plan_generation.rs`）、额外战车工厂（`ai_base_building.rs` 中的 `vera_extra_factory`）、超级武器防御（`superweapon/fire.rs`）、伪装探测（`combat/greatest_threat.rs`）与步兵自动部署（`techno_ai/mission_handlers.rs`）。
- `PersonalRules::original_ai` 与 `vera_ai::mod_scenario_root`：原版 AI 框与 mod 自有规则的默认值（`AssetManager::mod_supplies`），两者都合成进场景的规则根。
