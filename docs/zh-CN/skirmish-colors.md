---
layout: default
title: "大厅玩家颜色"
lang: zh-CN
---

# 大厅玩家颜色

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

尤里的复仇列出八种玩家颜色。VERA20k 最多容纳三十名玩家，因此它的遭遇战界面、局域网与在线房间以及“我的信息”都列出三十种：先是最初的八种，再是另外二十二种。其中没有黑色、白色或灰色。

这是 VERA20k 的功能。gamemd 没有这样的列表，所以只有它扩展的那处转换有原生地址（`Game_GetLinkedColor`，`0x0069A310`）。

## 保持原样的部分

- 前八种颜色、它们的顺序、色块与编号（0 到 7）。
- 观战者的色号（8）。
- 随机颜色。只要八种里还有空闲，随机就完全按 gamemd 的方式从八种中抽取，因此八名或更少玩家的比赛看起来和原来一样，除非有人手动挑选新颜色。玩家人数超过八名后，随机改为取用无人持有的新颜色，只有当列出的颜色全被占用时才复用。

## 颜色列表

八种之后的颜色由规则 INI 中的一个列表给出，顺序与大厅显示一致：

```ini
[SkirmishColors]
1=VeraBurgundy
2=VeraRose
3=MyTeal

[Colors]
MyTeal=123,255,145
```

- 每一行命名一个 `[Colors]` 条目。`[Colors]` 的值是 Hue、Saturation、Value，各取 0 到 255，与游戏里其他颜色一样。
- 列表最多容纳 22 个名字，后面的忽略。
- `[Colors]` 里没有的名字会被跳过，除非它是 VERA20k 自带的颜色（见下）。
- `none` 会被跳过，所以只写 `1=none` 时，大厅仍保留原来的八种。
- 重复列出的颜色，或八种颜色自己的某个 `[Colors]` 条目，只列一次。
- 没有 `[SkirmishColors]` 节时，大厅使用 VERA20k 的列表。
- 若规则的 `[Colors]` 条目少于原版八种所需的 15 个，就一种自带颜色也拿不到；它们的 `[Colors]` 定义的名字仍然可用。

把这一节写进 mod 的 `rulesmd.ini`。网络游戏中每位玩家都需要相同的列表，房间的设置界面从每位玩家自己的规则里读取它。

## VERA20k 自带的颜色

以下是默认列表，按顺序排列。取值位于 [`src/rules/skirmish_colors.ini`](../../src/rules/skirmish_colors.ini)。

| 名称 | H,S,V | 名称 | H,S,V |
| --- | --- | --- | --- |
| `VeraBurgundy` | 250,255,120 | `VeraMint` | 107,120,255 |
| `VeraRose` | 249,135,252 | `VeraSeaGreen` | 113,210,200 |
| `VeraHotPink` | 227,255,255 | `VeraTeal` | 123,255,145 |
| `VeraPlum` | 229,255,170 | `VeraAzure` | 138,255,215 |
| `VeraBrown` | 23,255,144 | `VeraRoyalBlue` | 168,255,215 |
| `VeraTan` | 18,150,195 | `VeraNavy` | 165,210,125 |
| `VeraBronze` | 41,240,190 | `VeraSteelBlue` | 139,240,125 |
| `VeraLime` | 54,255,235 | `VeraPeriwinkle` | 166,120,255 |
| `VeraOlive` | 49,159,140 | `VeraViolet` | 188,255,255 |
| `VeraNeonGreen` | 84,255,255 | `VeraLavender` | 185,120,175 |
| `VeraForest` | 86,251,120 | `VeraOrchid` | 204,165,255 |

要修改其中一种，在 `[Colors]` 里定义同名条目：

```ini
[Colors]
VeraTeal=120,255,200
```

规则 `[Colors]` 里没有的列表名字追加在原版条目之后，原版条目仍占原位。地图也可以在 House 的 `Color=` 里使用这些名字。

## 颜色如何编号

玩家的颜色在存档设置、回放与网络对局中只是一个数字：0 到 7 是原版八种，8 是观战者，9 到 30 按顺序对应上面的列表。gamemd 会把 9 及以上的数字直接当作配色方案索引传下去；VERA20k 则把 9 到 30 读作自己的列表，更高的数字仍按 gamemd 的方式处理。

## 团队颜色

快速团队设置的“团队颜色”在两人以上团队的遭遇战里，以及设置了团队的局域网或在线房间中，为每个团队划出列表中的一段。颜色按 `[Colors]` 的色相排序，圆环被切成每队一段，各段颜色数量相同，第一队以红色为中心，于是两队形成暖色对冷色。每队的玩家颜色分散在该队的区间内。只要每队都能装进原版八种颜色的范围，就只用这八种。列表足够长时，每位玩家仍得到不同的颜色，之后任何人都可以改自己的颜色。

游戏房间会把每个团队的名字写成其玩家的颜色：取多数玩家共有的色系；若无人过半（例如用过团队颜色之后），则取所有人颜色的混合。没有选定颜色的团队保留普通文字颜色。

## 旧版本与在线游戏

- 不发送任何新内容：房间本来就把每种颜色作为 0 到 255 的数字传输，大厅服务器原样转发。
- 在此列表之前构建的游戏无法与带此列表的游戏同场：局域网与在线游戏在开局前就会拒绝不同构建。
- 回到旧版本是安全的。自己的颜色保存为 `[MultiPlayer] Color=` 与 `ColorEx=`。新颜色保存为 `Color=0`，编号放进 `ColorEx=`，旧游戏会把它读成第一种颜色、且已选中。它下一次保存就会忘掉这个新颜色。电脑玩家的新颜色在那里变回随机。

## VERA20K 中由谁拥有

- `rules/skirmish_colors.rs`：列表、内置颜色，以及从颜色编号到 `[Colors]` 条目的转换（`SkirmishColorMode`）。
- `skirmish_launch.rs`：随机颜色的抽取（`draw_collision_free_color`）。
- `ui/skirmish_shell/state/combos.rs`：每个颜色框显示的列表（`available_color_choices`）。
- `app/frontend/skirmish_shell_render/controls.rs`：色块（`house_color_tint`）与团队名字的颜色（`team_caption_tint`）。
- `ui/team_tools.rs`：团队颜色的分段（`colors_by_team`），遭遇战与游戏房间都用它。
- `app/frontend/cncnet_spawn.rs`：`spawn.ini` 可以命名的颜色（`color`）；`app/spawn_probe.rs` 是 `--probe` 报告的列表（`color_names`）。

## 残留

- 新颜色在大厅下方的状态栏里没有名字；八种仍沿用 gamemd 的（`STT:PlayerColor*`）。
- 快速比赛仍用原版八种。保存的新颜色在那里按随机处理。
- 从 `spawn.ini` 开始的比赛采用 0 到 7 与 9 到 30，与房间一致；8 属于观战者，会被拒绝。`--probe` 会列出规则持有的额外颜色。`phobos` 构建的 `spawn.ini` 接受任意数字，此时 9 到 30 表示本列表，除非 `SkirmishUnlimitedColors` 打开。启动器只应把 9 到 30 发给此版本或更高版本：旧游戏会拒绝该 `spawn.ini`。
- 规则列表里没有的 9 到 30 的 `spawn.ini` 颜色（mod 自己更短的 `[SkirmishColors]`）不会被拒绝：它会走 gamemd 的转换，可能看起来像另一位玩家持有的八种之一。原版规则列出了全部 22 种。
- 加载界面用的是地图加载之前的规则来选择每位玩家的颜色。地图或模式 INI 若追加自己的 `[Colors]` 条目，可能让某个新颜色在那里显示成另一种；进入对局后是对的。
- 主机尚未把大厅未列出、由改动过的游戏发来的色号转成随机。它会像本列表之前那样，画成灰色或其他阵营颜色。
- 打开 Phobos 的 [`SkirmishUnlimitedColors`](phobos-skirmish-unlimited-colors.md) 时，大厅只列原版八种：那个钩子让每个色号都有自己的含义。
- 地图若用自己的规则改动 `[SkirmishColors]`，那场比赛里选中的颜色含义就会变；大厅显示的是地图加载前规则里的列表。
- Ares 的 `uimd.ini` 颜色槽仍未读取（[R2](ares-sidebar-ui-hooks.md)）。
