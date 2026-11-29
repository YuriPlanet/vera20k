---
layout: default
title: "VERA20k 地图格式"
lang: zh-CN
---

# VERA20k 地图格式 <a id="vera20k-map-format"></a>

[English](../map-format.md) · **简体中文** · [Deutsch](../de/map-format.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


适合编写地图编辑器和地图工具的人员。 VERA20k 地图是普通的尤里的复仇地图文件（`.map`、`.yrm` 或`.mmx`）。 VERA20k 以相同的方式读取原始游戏读取的每张地图。它还支持更大的地图、超过八名玩家以及带有 VERA 捆绑的易碎冰的雪地地图。地图的值选择这些要素。

如果您只想手工制作地图，[Modding VERA20k](modding.md#add-a-map) 更短。

## 原版游戏中仍在使用哪些地图 <a id="which-maps-still-play-in-the-original-game"></a>

在以下情况下，两种游戏都会使用地图：

- `[Map] Size=` 中的宽度加高度等于或小于 512，
- 它最多有八个起始航点（0 到 7），并且
- 它的绘制地形存在于原版游戏中。

超过大小或玩家限制的地图以及使用 VERA 冰块的地图需要 VERA20k。

## 用于雪图的捆绑冰块 <a id="bundled-ice-for-snow-maps"></a>

`[Map] Theater=SNOW` 和 `VeraIce=yes` 为此地图选择 VERA 的冰块。使用`[Basic] NewINIFormat=4`。使用字节偏移量 4 处的 32 位小端瓦片编号、偏移量 8 处的子瓦片 0、偏移量 9 处的高度以及偏移量 10 处的每单元冰生长标志写入普通的 11 字节 `IsoMapPack5` 单元记录。瓦片 ID 4096、4160 和 4224 是固体冰。原始雪地砖 ID 保留其正常含义。参见[tile numbers and editor setup](ts-ice.md#use-the-bundled-ice-in-a-map)。

## 地图尺寸 <a id="map-size"></a>

`[Map] Size=X,Y,Width,Height`：宽度加高度最大可达 **1024**。宽度加高度超过 1024，或者宽度或高度为 0 的地图将被拒绝。

宽度加高度还决定了覆盖包的布局方式：

|宽度+高度|布局| `[OverlayPack]` 和 `[OverlayDataPack]`，解码后 |
| --- | --- | --- |
|高达 512 |原创| 512 × 512 字节，单元位于 `ry * 512 + rx` |
| 513 至 1024 |扩展| 1024 × 1024 字节，单元位于 `ry * 1024 + rx` |

仅根据尺寸选择布局，而不是根据覆盖层的位置。即使所有矿石都位于单元格 512 下方，300 × 300 的地图也会使用扩展布局。

两个包的每个单元都保留一个字节，与原始版本一样：`[OverlayPack]` 中的覆盖类型（无 255），`[OverlayDataPack]` 中的帧。编码不变（LCW 块、编号行上的 base64）。写`NewINIFormat=4`。 VERA20k 不读取双字节覆盖类型 (`NewINIFormat=5`)：这样的包是 VERA20k 预期大小的两倍并被丢弃，因此地图加载时没有覆盖。一张地图最多可以使用 255 种叠加类型。

`[IsoMapPack5]` 不变：每个单元记录已经拥有自己的 16 位`rx` 和`ry`。对象列表（`[Structures]`、`[Units]`、`[Infantry]`、`[Aircraft]`）和`[Smudge]` 也未更改，因为它们将 X 和 Y 写为单独的数字。

### rx` 为 1000 或更多的单元格 <a id="cells-with-`rx`-of-1000-or-more"></a>

`[Waypoints]`、`[Terrain]` 和 `[CellTags]` 用一个数字 `ry * 1000 + rx` 命名一个单元格，如原始版本所示（`[Terrain]` 和 `[CellTags]` 当 `NewINIFormat` 低于 4 时使用 `ry * 128 + rx`，这对于这些地图来说太小）。 `rx` 为 1000 或更大的单元格不能以这种方式写入：数字作为不同的单元格读回。 `ry`没有这样的限制。编辑者不应让航点、地形对象或单元标签出现在那里。这只对宽度加高度接近 1000 或更大的地图很重要，并且仅适用于沿其远边缘的单元格。

## 超过八名玩家 <a id="more-than-eight-players"></a>

`[Basic] MaxPlayers=` 是原始游戏已为其地图列表读取的键。 VERA20k 以同样的方式读取它，从 9 到 120 的值也可以为那么多玩家制作一张地图。 VERA20k仅当地图为每个玩家都有一个起始航点时才使用它，从0开始编号：对于`MaxPlayers=12`，航点0到11。在该范围内缺少航点会关闭设置，并且地图被视为具有最多八个起点的普通地图。低于 9 或高于 120 的值不会添加玩家。

如果没有 `MaxPlayers=`，VERA20k 会将航路点 0 到 7 计为起点，与原始版本一样。

VERA20k自己的随机地图用相同的数字写出两种拼写：`MinPlayer`/`MaxPlayer`和`MinPlayers`/`MaxPlayers`。

### 起始航点仍然是航点 <a id="start-waypoints-are-still-waypoints"></a>

起点是一个普通的路径点，也标记玩家开始的位置。触发器、团队脚本和其他需要路径点的东西仍然可以使用它，因为它们可以在任何地图上使用路径点 0 到 7。在 30 名玩家的地图上，航点 12 是玩家 13 的起点，也可以是触发器发送增援的地方。网络房间仍然最多可容纳三十名玩家；离线小冲突的计数较多。

地图无法将路径点放置在 `MaxPlayers` 下方除起点以外的任何位置。在新地图上，从 `MaxPlayers` 开始编号其他点。按键转到 701，699 是主小区，除非 `[Basic] HomeCell=` 指定了另一个小区。使用 8 个及以上航路点作为自己的点的旧地图需要对这些点重新编号，无论它们在哪里使用，然后才能容纳更多玩家。当触发器、团队或脚本使用更多玩家会变成起点的路径点时，编辑者应该发出警告。

### 适合 9 至 120 名玩家的房屋 <a id="houses-for-players-9-to-120"></a>

最初将其八个起始房屋命名为 `<Player @ A>` 至 `<Player @ H>`，编号为 4475 至 4482。VERA20k 继续命名为一百二十：`<Player @ I>` 至 `<Player @ Z>`，然后 `<Player @ AA>` 至 `<Player @ AZ>`，`<Player @ BA>` 至 `<Player @ BZ>`，`<Player @ CA>` 至 `<Player @ CZ>`，`<Player @ DA>` 至 `<Player @ DP>`，编号为 `<Player @ DA>` 至 `<Player @ DP>`。 4475 到 4594。团队类型的 `House=` 采用名称，而夺取房屋的触发事件或操作采用编号。

### 地图列表中的起始标记 <a id="the-start-markers-in-the-map-list"></a>

地图列表从 `[Header]` 绘制编号的起始标记：`StartX`、`StartY`、`Width`、`Height`、`NumberStartingPoints`，并为每个起始点绘制一条 `WaypointN=x,y` 线（从 `Waypoint1` 开始）。 `NumberStartingPoints` 最多可达 120 个。如果标头缺少五个字段中的任何一个，`Width` 或 `Height` 为 0 或更少，或者计数为 0 或更少或超过 120，则会跳过该地图，并且列出地图时不带标记。

## 在线玩 <a id="playing-online"></a>

离线遭遇战可容纳全部 120 名玩家。一个网络房间最多可以有 30 名玩家使用同一个创作的地图。超过 30 个开始的随机地图种子可以离线玩。

一张大地图会像任何其他地图一样发送给没有大地图的玩家，最多可达大厅的地图文件 8 MiB 限制 ([lobby protocol](lobby-protocol.md))。比赛中的每个人都运行相同的 VERA20k 版本，因此所有人都以相同的方式读取地图。
