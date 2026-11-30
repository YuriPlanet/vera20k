---
layout: default
title: "游戏结束画面"
lang: zh-CN
---

# 游戏结束画面 <a id="end-game-screens"></a>

[English](../ini-end-game-screens.md) · **简体中文** · [Deutsch](../de/ini-end-game-screens.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


`[EndGameScreens]` 让规则集说明比赛结束时的情况。一场比赛有两个地方结束，他们曾经分享一张图片和一个主题；它们现在是具有单独密钥的单独两半：

* **判决** — 在决定比赛的战场上升起的卡片，位于零售 `GRFXTXT` 横幅占据的位置 (`Tactical 6D4B25 -> 6D4E20`)，主题由此开始；
* **乐谱页面** — 对话`0x108`的背景和主题。

这是一个产品扩展：gamemd 根本不读取`[EndGameScreens]`。它提供的唯一本机路径是它投影到的路径 - 上面的横幅槽和乐谱对话框自己的背景 (`0x0072D730`) 和主题文字 (`0x0082FEBC` `SCORE`)。

## 登记处 <a id="registry"></a>

```ini
[EndGameScreens]
0=AlliedEnd
1=SovietEnd
```

`N=Section` 将`[Section]` 注册为条目。适用的条目是按注册顺序排列的第一个条目，它命名了**本地玩家**国家/地区并说明了有关结果的内容 - 因此首先写狭窄的条目，最后写一个包罗万象的条目。没有 `Country=` 的部分涵盖每个国家/地区； `*` 或`All` 意思相同。国家名称是`[Countries]` 的键，不区分大小写。

## 一项 <a id="one-entry"></a>

```ini
[AlliedEnd]
Country=Americans,British,French,Germans,Alliance

; the verdict: the RA3 Allied card, whole and unclipped
VictoryArt=ENDAWIN.SHP
VictoryPalette=ENDAWIN.PAL
VictoryMusic=Power
DefeatArt=ENDALOS.SHP
DefeatPalette=ENDALOS.PAL
DefeatMusic=InDeep

; the score page: Allied artwork behind the score columns
ScoreVictoryArt=SCAWIN.SHP
ScoreVictoryPalette=SCAWIN.PAL
ScoreVictoryMusic=SCORE
ScoreDefeatArt=SCALOS.SHP
ScoreDefeatPalette=SCALOS.PAL
ScoreDefeatMusic=SCORE
```

|关键|意义|
|---|---|
| `VictoryArt=` / `DefeatArt=` | SHP 的**第一帧**是卡片。必须安装；游戏无法打开的情况会被记录下来并保留零售图片。 |
| `VictoryPalette=` / `DefeatPalette=` | 可选，每件作品一份。省略：侧面的调色板，这是用侧面自己的颜色绘制的图片想要的。 |
| `VictoryMusic=` / `DefeatMusic=` | `theme.ini` / `thememd.ini` 中`[Themes]` 的**主题名称**，而不是文件名。乐谱页面自己的键是`ScoreVictoryMusic=` / `ScoreDefeatMusic=`。 |

任何一半都可以单独写。只写一半的乐谱就离开了战场；只写下一半的判决，就会让乐谱页面留下其副主题。

**音乐是主题，而不是曲目。** 名称必须在 `[Themes]` 中声明（`theme.ini` 对于 RA2 的集合，`thememd.ini` 对于尤里的复仇，或 mod 的 [declared theme catalog](ini-roots.md)），并且该条目的 `Sound=` 命名音频。 Retail自己的比赛结束主题是`SCORE`；比赛中的播放列表主题（`Power`、`InDeep`、`Motorized`，... — 完整列表位于`[Themes]`）也有效，并且是一个独特的判决主题通常想要的。

## 图片 <a id="pictures"></a>

|一半|插槽|尺寸|
|---|---|---|
| 判决卡 | 战术视口，居中；侧边栏和雷达保持未被覆盖 | 为 `GRFXTXT` 的 354x512 创作，整体绘制 — 从未裁剪 |
| 分数背景 | 整个 800x600 乐谱对话框，位于列后面 | 填充对话框；裁剪为 4:3 |

`tools/end_game_cards.py` 将 RA3 的最终游戏艺术转换为两半：

```sh
python -m tools.end_game_cards --sources <ra3-art-dir> --out <game-dir>
```

横幅以未剪辑的 354x512 尺寸显示（RA3 卡是横幅，而不是乐谱页 - 早期的混淆，为 2:1 的图片提供了 4:3 的插槽）；乐谱页面从壁纸中裁剪出来以填充对话框。

## 节奏，按顺序 <a id="the-beat-in-order"></a>

`Custom End Game Movie` **开启**，并且被击败的计算机指挥官有一个失败的片段：

1. 最后一个对手倒下：判决的卡片会在横幅槽中升起 - 当规则指定一个国家时，该国自己的图片，否则为零售图片 - 并且剪辑在雷达窗口中开始。两者共享屏幕：卡片位于战术视图中央，剪辑在其旁边的雷达窗口中播放；
2. 战场继续为零售`SavourDelay`运行，然后结果被发布并且战场停止，在与关闭时相同的帧上，在回放或无头运行中。一旦没有剪辑挡住，就会说出结果自己的台词（“你赢了”或“你输了”）；
3. 判决的主题从结果开始，剪辑的其余部分在停止的战场上方和卡片下方播放；
4. 剪辑结束：拆解淡出，取而代之的是乐谱页面。卡牌的节拍是从卡牌出现的帧开始计算的，因此已经在其下方播放的剪辑不会留下额外的等待；没有剪辑的判决保留了整整三秒。

当开关**关闭**时，没有剪辑，也没有等待：当结果发布时，卡片会升起，持续三秒钟，零售拆解占据屏幕。

**提前离开。** 当剪辑播放时，游戏内菜单仍然打开（侧边栏菜单按钮或 Esc）。中止任务会剪切剪辑并直接进入相同的分数页面：在剪辑开始之前，结果已发布，其分数已锁定，因此所有数字都不会改变。

**放弃比赛。** 在小冲突期间中止任务会在分数页面结束，而不是返回 shell，其中显示玩家离开时比赛获得的计数器。这些行是原始统计数据：被放弃的比赛没有最终优势，因此不会为其抽取幸存者的胜利奖金（并且场景 RNG 保持不变）。该页面采用副主题和`[EndGameScreens]` 的一半。带有 `SkipScore` 集的地图、战役任务、LAN/WOL 比赛和合作回合都有各自的出口。

在结果之后，分数不再重要：击杀数、损失数和经过的时间会停止在发布的帧上。

## 开关 <a id="switches"></a>

选项中的三个切换，存储为`VERA.INI`中的`[VERA]`键，默认情况下全部打开：

|选项 | `[VERA]`键|它控制什么 |
|---|---|---|
| 自定义游戏结束横幅 | `CustomEndGameBanner=` | 卡片及其主题 |
| 自定义最终游戏得分 | `CustomEndGameScore=` | 乐谱页面的背景和主题 |
| 定制最终游戏电影 | `CustomEndGameMovie=` | 卡牌和得分页是否等待失败指挥官剪辑 |

他们都没有改变模拟：无论他们说什么，结果都会在同一帧上发布。

## 哪些模式得到什么 <a id="which-modes-get-what"></a>

| |判决卡|分数页面艺术|判决主题|丢失指挥官的剪辑|
|---|---|---|---|---|
| 小冲突 | 是的 | 是的 | 是的 | 是的，拆解正在等待着它 |
| 局域网/网络 | 是的 | 是的 | 是的 | 不，但卡的 3 秒仍然将分数对话框比零售晚 3 秒 |
| 活动 | 没有 | 没有 | 没有 | 否 - 任务使用自己的结果对话框 |
| 回放回放 | 没有 | 没有 | 没有 | 否 — 录制的流拥有计时 |
| 观察家 | 没有自己的卡 | 零售页面 | 零售主题 | 没有 |
| 被遗弃的小冲突 | 否（比赛自己的退出） | 是的 | 输一半 | 否 — 分数页面是即时的 |
