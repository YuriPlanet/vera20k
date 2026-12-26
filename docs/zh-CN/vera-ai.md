---
layout: default
title: "VERA AI"
lang: zh-CN
---

# VERA AI

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

在遭遇战、局域网和在线房间中，可以为每个电脑席位单独选择 AI。

- **简单**、**中等**和**冷酷**分别使用对应难度的西木原版 AI，遵循本局的 AI 小队和建造规则。
- **VERA AI** 使用自适应指挥官，根据战况调整生产和进攻计划。

## 谁会使用 VERA AI

即使模组或地图自带规则，新对局也按各席位的选择分配 AI。旧版的 `[General] VeraAI=` 设置不会改变这一选择。战役和地图预设阵营保留各自的行为。存档和旧回放沿用录制时的 AI。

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

存档和旧回放保留原对局中使用的 AI。载入已保存的房间设置开始新对局时，简单、中等、冷酷和 VERA AI 按新的对应关系分配。

联机时，所有玩家使用同一构建版本，各电脑席位按房间中的选择使用对应的 AI。

## 正面对局

`sim-bench` 无头运行整场遭遇战，可以让一个 AI 对阵另一个：

```sh
python -m tools.cargo_run -- run --profile fast -p vera20k-core --bin sim-bench -- \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty vera,hard --country Russia --seed 1 --ticks 60000
```

使用 `--difficulty vera,hard` 让 VERA AI 对战冷酷难度的原版 AI。再用 `--difficulty hard,vera` 交换双方的起始位置，进行第二场对局。

## 代码

- `src/rules/vera_ai.rs`：`AiProfile`、内建值（`VeraAiRules`）与 `AiRules`，后者把其阵营读取的列表交给每个 AI 消费者。
- `HouseState::play_ai_profile`：遭遇战启动（`populate_launch_houses`）在 `SetDifficulty`（`0x4F6EC0`）之后为每台电脑设置一次 AI，并按 VERA AI 的值重新设定其首次队伍检查与 `RepairDelay`。
- 消费者：队伍创建（`ai_team_creation.rs`）、基地计划（`base_plan_generation.rs`）、额外战车工厂（`ai_base_building.rs` 中的 `vera_extra_factory`）、超级武器防御（`superweapon/fire.rs`）、伪装探测（`combat/greatest_threat.rs`）与步兵自动部署（`techno_ai/mission_handlers.rs`）。
- `SkirmishLaunchSession::computer_profile` 为每个席位选择 AI。旧回放沿用录制时的选择。
