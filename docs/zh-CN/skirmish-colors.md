---
layout: default
title: "大厅玩家颜色"
lang: zh-CN
---

# 大厅玩家颜色 <a id="lobby-player-colours"></a>

[English](../skirmish-colors.md) · **简体中文** · [Deutsch](../de/skirmish-colors.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


尤里的复仇列出了八种玩家颜色。 VERA20k 最多可容纳 30 个玩家，因此它的小冲突屏幕、LAN 和在线游戏室以及“我的信息”列出了 30 个：首先是相同的 8 个，然后是另外 22 个。没有一个是黑色、白色或灰色的。

这是 VERA20k 的一项功能。 gamemd 没有这样的列表，因此只有它扩展的转换才有本机地址（`Game_GetLinkedColor`、`0x0069A310`）。

## 什么保持原样 <a id="what-stays-as-in-the-original"></a>

- 前八种颜色、它们的顺序、它们的样本和它们的编号（0 到 7）。
- 观察者的色号 (8)。
- 随机颜色。虽然八个颜色之一是免费的，但随机从八个颜色中抽取的方式与 gamemd 完全相同，因此八名或更少玩家的比赛看起来是一样的，除非有人手动选择一种新颜色。如果玩家人数超过 8 名，则随机会采用无人持有的新颜色，并且仅当每种列出的颜色都被采用时才重复使用颜色。

## 名单 <a id="the-list"></a>

八个后面的颜色是规则 INI 中的列表，按照大厅显示它们的顺序：

```ini
[SkirmishColors]
1=VeraBurgundy
2=VeraRose
3=MyTeal

[Colors]
MyTeal=123,255,145
```

- 每行命名一个 `[Colors]` 条目。 `[Colors]` 值是色调、饱和度、值，每个值都是 0 到 255，与游戏中的所有其他颜色一样。
- 该列表最多包含 22 个名字。后面的就被忽略了。
- `[Colors]` 没有的名称将被跳过，除非它是 VERA20k 自己的名称之一（如下）。
- `none` 被跳过，所以 `1=none` 独自离开大厅，留下了原来的八个。
- 列出两次的颜色，或八个自己的 `[Colors]` 条目之一，仅列出一次。
- 如果没有 `[SkirmishColors]` 部分，大厅将使用 VERA20k 的列表。
- `[Colors]` 少于原始 8 个条目所需的 15 个条目的规则不会获得 VERA20k 自己的颜色；他们的 `[Colors]` 定义的名称仍然有效。

将该部分放入 mod 的 `rulesmd.ini` 中。在网络游戏中，每个玩家都需要相同的列表，并且房间的设置屏幕从每个玩家自己的规则中读取该列表。

## VERA20k自己的颜色 <a id="vera20ks-own-colours"></a>

这些是默认列表，按顺序排列。他们的价值观存在于[`src/rules/skirmish_colors.ini`](../src/rules/skirmish_colors.ini)。

|名称 | H、S、V |名称 | H、S、V |
| --- | --- | --- | --- |
| `VeraBurgundy` | 250,255,120 | 250,255,120 `VeraMint` | 107,120,255 | 107,120,255
| `VeraRose` | 249,135,252 | 249,135,252 `VeraSeaGreen` | 113,210,200 | 113,210,200
| `VeraHotPink` | 227,255,255 | 227,255,255 `VeraTeal` | 123,255,145 | 123,255,145
| `VeraPlum` | 229,255,170 | 229,255,170 `VeraAzure` | 138,255,215 | 138,255,215
| `VeraBrown` | 23,255,144 | 23,255,144 `VeraRoyalBlue` | 168,255,215 | 168,255,215
| `VeraTan` | 18,150,195 | 18,150,195 `VeraNavy` | 165,210,125 | 165,210,125
| `VeraBronze` | 41,240,190 | 41,240,190 `VeraSteelBlue` | 139,240,125 | 139,240,125
| `VeraLime` | 54,255,235 | 54,255,235 `VeraPeriwinkle` | 166,120,255 | 166,120,255
| `VeraOlive` | 49,159,140 | 49,159,140 `VeraViolet` | 188,255,255 | 188,255,255
| `VeraNeonGreen` | 84,255,255 | 84,255,255 `VeraLavender` | 185,120,175 | 185,120,175
| `VeraForest` | 86,251,120 | 86,251,120 `VeraOrchid` | 204,165,255 | 204,165,255

要更改一个，请在 `[Colors]` 中定义相同的名称：

```ini
[Colors]
VeraTeal=120,255,200
```

规则`[Colors]` 省略的列出名称添加在规则自己的条目之后，因此原始条目保留其位置。地图也可以在 House 的 `Color=` 中使用这些名称。

## 颜色是如何编号的 <a id="how-a-colour-is-numbered"></a>

玩家的颜色是保存的设置、回放和网络游戏中的一个数字：0到7代表原始八个，8代表观察者，9到30代表上面的顺序。 gamemd 直接传递从 9 开始的数字作为颜色方案索引； VERA20k 将 9 到 30 作为其列表，并根据 gamemd 保留任何更高的数字。

## 团队颜色 <a id="team-colors"></a>

快速团队设置的团队颜色，在与两个或更多团队的小冲突中以及在设置了团队的 LAN 或在线游戏室中，为每个团队提供了自己的列表范围。颜色按 `[Colors]` 色调排序，圆圈被分成每个团队的一个范围，每个团队的颜色数量相同，第一团队以红色为中心，因此两个团队变得温暖对抗冷色。每支球队的球员的颜色都分布在其范围内。虽然每支球队都符合其最初的八支球队的范围，但只有这八支球队被使用。当列表足够时，每个玩家仍然会获得不同的颜色，并且任何人都可以在之后更改他们的颜色。

游戏室用其玩家的颜色写下每个团队的名称：大多数人共享的颜色系列，或者当没有人占多数时（如团队颜色之后），则为所有颜色的混合。没有选择颜色的团队保留纯文本颜色。

## 旧版本和在线游戏 <a id="older-versions-and-online-play"></a>

- 没有发送任何新内容：房间已经将每种颜色作为 0 到 255 之间的数字进行传送，并且大厅服务器将其原样传递。
- 在此列表之前的游戏不能与具有该列表的游戏进行比赛：局域网和在线游戏在开始之前就已经拒绝了不同的版本。
- 返回旧版本是安全的。您自己的颜色将保存为`[MultiPlayer] Color=` 和`ColorEx=`。新颜色保存为`Color=0`，其编号为`ColorEx=`，旧游戏将其读取为选择的第一种颜色。它的下一次保存会忘记新颜色。电脑玩家的新颜色以随机形式返回。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/skirmish_colors.rs`：列表、内置颜色以及从颜色编号到其 `[Colors]` 条目 (`SkirmishColorMode`) 的转换。
- `skirmish_launch.rs`：随机颜色绘制（`draw_collision_free_color`）。
- `ui/skirmish_shell/state/combos.rs`：每个颜色框显示的列表（`available_color_choices`）。
- `app/frontend/skirmish_shell_render/controls.rs`：样本 (`house_color_tint`) 和团队名称的颜色 (`team_caption_tint`)。
- `ui/team_tools.rs`：团队颜色的范围（`colors_by_team`），冲突和游戏室使用。
- `app/frontend/cncnet_spawn.rs`：`spawn.ini` 可以命名的颜色 (`color`)，`app/spawn_probe.rs` 列表 `--probe` 报告 (`color_names`)。

## 残差 <a id="residuals"></a>

- 新颜色在大厅下方的状态栏中没有名称；八个保持gamemd（`STT:PlayerColor*`）。
- 快速比赛在最初的八场比赛中进行。保存的新颜色在那里作为随机颜色。
- 从 `spawn.ini` 开始的比赛采用颜色 0 到 7 和 9 到 30，就像房间一样； 8 是观察者的，被拒绝。 `--probe` 列出了规则所保留的额外颜色。 `phobos` 版本的 `spawn.ini` 可以采用任何数字，并且 9 到 30 表示此列表，除非 `SkirmishUnlimitedColors` 打开。启动器应仅向此版本或更高版本发送 9 到 30：较旧的游戏拒绝 `spawn.ini`。
- 规则列表不包含从 9 到 30 的 `spawn.ini` 颜色（mod 自己的较短 `[SkirmishColors]`）不会被拒绝：它经过 gamemd 的转换，并且看起来像其他玩家拥有的八个颜色之一。零售规则列出了全部 22 项。
- 加载屏幕根据地图之前加载的规则选择每个玩家的颜色。添加自己的 `[Colors]` 条目的地图或模式 INI 可以使新的颜色显示为另一种颜色；在比赛中这是正确的。
- 主机尚未将其大厅未列出、由更改的游戏发送的颜色编号转为随机。它绘制为灰色或其他房屋颜色，如在此列表之前一样。
- 当 Phobos [`SkirmishUnlimitedColors`](phobos-skirmish-unlimited-colors.md) 打开时，大厅只列出原来的八个：该钩子赋予每个颜色数字自己的含义。
- 其自身规则更改的地图 `[SkirmishColors]` 会更改该比赛中所选颜色的颜色；大厅显示地图之前加载的规则列表。
- Ares 的 `uimd.ini` 颜色槽仍未读取 ([R2](ares-sidebar-ui-hooks.md))。
