---
layout: default
title: "游戏结束画面"
lang: zh-CN
---

# 游戏结束画面

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

`[EndGameScreens]` 让一套规则说明比赛结束时是什么样子。比赛结束的地方有两处，过去它们共用一张图片和一个主题；现在拆成各自独立的两半，各有自己的键：

* **结局判定**——在决出胜负的战场上升起的那张卡片，占原版 `GRFXTXT` 横幅所在的槽位（`Tactical 6D4B25 -> 6D4E20`），主题随之开始；
* **结算画面**——对话框 `0x108` 的背景与主题。

这是产品扩展：gamemd 完全不读取 `[EndGameScreens]`。它唯一触及的原生路径，就是它投射到的那几处——上面的横幅槽，以及结算对话框自己的背景（`0x0072D730`）与主题字面量（`0x0082FEBC` 的 `SCORE`）。

## 注册表

```ini
[EndGameScreens]
0=AlliedEnd
1=SovietEnd
```

`N=Section` 把 `[Section]` 注册为一个条目。生效的是按注册顺序第一个既指明**本地玩家**国家、又对结果有所说明的条目——所以把范围窄的条目写在前面，兜底条目放在最后。没有 `Country=` 的节覆盖所有国家；`*` 或 `All` 意思相同。国家名就是 `[Countries]` 的键，不区分大小写。

## 单个条目

```ini
[AlliedEnd]
Country=Americans,British,French,Germans,Alliance

; 结局判定：RA3 盟军卡片，整张、不裁剪
VictoryArt=ENDAWIN.SHP
VictoryPalette=ENDAWIN.PAL
VictoryMusic=Power
DefeatArt=ENDALOS.SHP
DefeatPalette=ENDALOS.PAL
DefeatMusic=InDeep

; 结算画面：比分列后面的盟军美术
ScoreVictoryArt=SCAWIN.SHP
ScoreVictoryPalette=SCAWIN.PAL
ScoreVictoryMusic=SCORE
ScoreDefeatArt=SCALOS.SHP
ScoreDefeatPalette=SCALOS.PAL
ScoreDefeatMusic=SCORE
```

| 键 | 含义 |
|---|---|
| `VictoryArt=` / `DefeatArt=` | SHP，其**第一帧**就是卡片。必须已安装；游戏打不开的那张会被记录，并继续用原版图片。 |
| `VictoryPalette=` / `DefeatPalette=` | 可选，每张美术一个。省略时用阵营调色板——用阵营自己的颜色绘制的图片正需要它。 |
| `VictoryMusic=` / `DefeatMusic=` | `theme.ini` / `thememd.ini` 中 `[Themes]` 的**主题名**，绝不是文件名。结算画面自己的键是 `ScoreVictoryMusic=` / `ScoreDefeatMusic=`。 |

两半都可以单独写。只写结算那一半，战场保持原版；只写判定那一半，结算画面保持原版并沿用其阵营主题。

**音乐是主题，不是曲目。** 名字必须在 `[Themes]` 里声明（RA2 的集合在 `theme.ini`，尤里的复仇在 `thememd.ini`，或 mod 的[已声明主题目录](ini-roots.md)），并由该条目的 `Sound=` 指定音频。原版自己的赛后主题是 `SCORE`；对局内的播放列表主题（`Power`、`InDeep`、`Motorized` 等，完整列表在 `[Themes]`）同样可用，而单独的判定主题通常正是想要这类。

## 图片

| 一半 | 槽位 | 尺寸 |
|---|---|---|
| 判定卡片 | 战术视口中央；侧边栏与雷达不被覆盖 | 按 `GRFXTXT` 的 354x512 制作，整张绘制——从不裁剪 |
| 结算背景 | 整个 800x600 结算对话框，位于各列之后 | 填满对话框；裁成 4:3 |

`tools/end_game_cards.py` 把 RA3 的结束画面美术转成这两半：

```sh
python -m tools.end_game_cards --sources <ra3-art-dir> --out <game-dir>
```

横幅输出为 354x512、不裁剪（RA3 的卡片是横幅，不是结算页——早先的混淆把 2:1 的图片塞进了 4:3 的槽位）；结算页则从壁纸裁出来填满对话框。

## 时序

在 `CustomEndGameMovie=yes`、且被击败的电脑指挥官有一段失败片段时：

1. 最后一名对手倒下：结局判定的卡片在横幅槽中升起——规则集指定了国家就用该国自己的图片，否则用原版图片——同时片段在雷达窗口开始播放。两者共占屏幕：卡片居中于战术视图，片段在旁边的雷达窗口播放；
2. 战场继续按原版的 `SavourDelay` 运行，随后结果发布、战场停止；无论开关关闭、回放还是无头运行，都停在同一帧。结果自己的台词（“你胜利了”或“你已失败”）在没有片段挡路时立刻说出；
3. 结局判定的主题随结果开始，片段其余部分在停止的战场之上、卡片之下播完；
4. 片段结束：收场淡出，结算画面接管。卡片的节拍从卡片出现的那一帧算起，所以已经在它下面播过的片段不会带来额外等待；没有片段的判定保留完整三秒。

开关**关闭**时没有片段也没有等待：结果一发布卡片就升起，停留三秒，然后由原版收场接管屏幕。

**提前离开。** 片段播放期间，游戏内菜单仍可打开（侧边栏菜单按钮或 Esc）。在那里选择“中止任务”会截断片段，直接进入同一个结算画面：结果在片段开始前就已发布、比分也已锁定，因此数字一个都不会变。

**放弃比赛。** 遭遇战中执行“中止任务”会停在结算画面而不是返回外壳，计数器取玩家离开时比赛已获得的值。这些行是原始统计：放弃的比赛没有终局边界，因此不会为幸存者抽取胜利奖励（场景 RNG 也保持不动）。结算画面取阵营主题与 `[EndGameScreens]` 中失败的那一半。设置了 `SkipScore` 的地图、战役任务、局域网/WOL 对局与合作回合保留各自的退出方式。

结果发布之后比分不再累计：击杀、损失与用时都停在发布的那一帧。

## 开关

`VERA.INI` 的 `[VERA]` 下有三个键，默认均为 `no`，任何菜单都不显示它们。请先退出游戏，把需要的键设为 `yes`，再重新启动：

| `[VERA]` 键 | 控制什么 |
|---|---|
| `CustomEndGameBanner=` | 卡片及其主题 |
| `CustomEndGameScore=` | 结算画面的背景与主题 |
| `CustomEndGameMovie=` | 卡片与结算画面是否等待失败指挥官的片段 |

自带结局画面的模组可以替玩家开启它们：在其 `veraprofile.json` 的 `"settings"` 中把相同的键设为 `true`。

三者都不改变模拟：无论怎么设置，结果都在同一帧发布。

## 各模式得到什么

| | 结局卡片 | 结算画面美术 | 结局主题 | 失败指挥官的片段 |
|---|---|---|---|---|
| 遭遇战 | 是 | 是 | 是 | 是，且收场会等它 |
| 局域网 / WOL | 是 | 是 | 是 | 否，但卡片的 3 秒仍让结算对话框比原版晚 3 秒 |
| 战役 | 否 | 否 | 否 | 否——任务使用自己的结果对话框 |
| 回放 | 否 | 否 | 否 | 否——录制的流决定时序 |
| 观战者 | 没有自己的卡片 | 原版画面 | 原版主题 | 否 |
| 放弃的遭遇战 | 否（用比赛自己的退出） | 是 | 失败的一半 | 否——结算画面立即出现 |
