---
layout: default
title: "可选的 Ares 随机地图生成器扩展"
lang: zh-CN
---

# 可选的 Ares 随机地图生成器扩展 <a id="optional-ares-random-map-generator-extensions"></a>

[English](../ares-rmg.md) · **简体中文** · [Deutsch](../de/ares-rmg.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 3.0 (`Misc/RMG.cpp`) 扩大了随机地图对话框，将城市区域添加到生成的地图中并修复了三个生成器错误。每个构建都会在加载 Ares.dll 时执行此操作：游戏以 Ares 方式读取，作为附带 `ares.mix` 或 [Ares setting](ares.md#the-ares-setting) On 的选定 mod。其他游戏会忽略下面的按键并保留常用对话框和生成器。

```ini
; RMGMD.INI, read on the process's first RMGMD.INI read only
[General]
GenerateUrbanAreas=no   ; the Urban Areas box's first value

[Urban]
Structures=CABUNK01,CABUNK02,CAARMY01,CAARMY02,CAARMY03,CAARMY04,CACHIG03,CANEWY01,CANEWY14,CANWY09,CANWY26,CANWY25,CATEXS07
Infantry=CIV1,CIV2,CIV3,CIVA,CIVB,CIVC
Vehicles=TRUCKA,TRUCKB,COP,EUROC,SUVW,SUVB,FTRK,AMBU
```

列表仅以逗号分隔 (`VectorNames::Tokenize`)：空条目消失，空格保留在名称中。 Retail `RMGMD.INI` 不设置这些键，因此应用上面的默认值。

## 它的作用 <a id="what-it-does"></a>

- 地形列表从群岛开始，剧场列表获得雪后沙漠；维拉的厄本跟着他们。
- 城市区域框打开城市区域。 Surprise Me 选择地形，然后剧院从列出的条目中，从一个原始主要抽奖的低位设置盒子，然后像库存一样抽出其余部分。
- 设置该框后，在区域重置后，生成的地图最多可以在市区进行十次尝试。每个区域都有一个由 100 到 2000 个单元组成的铺面区域，铺设东西向道路，然后是带有十字路口和中央隔离带的南北向道路，在铺砌地面上放置中立`[Urban] Structures`，一到五个中立`[Urban]`步兵或车辆，以及铺砌广场。
- 修复了在每个游戏中读取Ares方式的问题，除了最后一个，每个游戏都采用：
  - 长于宽度的低桥面板未放置`ValidateLowBridgeDeckArea`。
  - 桥梁和城市道路末端始终占据路端块；可以交换直线路段的硬币永远不会被抽出。
  - 没有 `[General] Medians=` (SNOWMD.INI) 的剧院读取图块集 71，即其铺好的道路位。这也改变了每个雪图（无论是否生成）的铺路 LAT 豁免。

## 挂钩 <a id="hooks"></a>

|钩| Ares.dll |名称 |处置 |
|---|---|---|---|
| `0x545904` | `1006A920` | IsometricTileTypeClass_CreateFromINIList_MediansFix | IsometricTileTypeClass_CreateFromINIList_MediansFix | IsometricTileTypeClass_CreateFromINIList_MediansFix移植：`map/theater.rs` `medians_ordinal` |
| `0x58FA51` | `1006ADB0` | RMG_PlaceWEBridge |移植：`rmg/phases/bridge_deck.rs` `unvalidated_axis` |
| `0x58FE7B` | `1006AD90` | RMG_PlaceNSBridge | RMG_PlaceNSBridge |移植：相同 |
| `0x58FBDD` | `1006AD50` | RMG_FixPavedRoadEnd_Bridges_East | RMG_FixPavedRoadEnd_Bridges_East | RMG_FixPavedRoadEnd_Bridges_East移植：`bridge_deck.rs` `stamp_end` |
| `0x58FCC6` | `1006AD80` | RMG_FixPavedRoadEnd_Bridges_West | RMG_FixPavedRoadEnd_Bridges_West |移植：相同 |
| `0x59000E` | `1006AD60` | RMG_FixPavedRoadEnd_Bridges_North | RMG_FixPavedRoadEnd_Bridges_North |移植：相同 |
| `0x5900F7` | `1006AD70` | RMG_FixPavedRoadEnd_Bridges_South | RMG_FixPavedRoadEnd_Bridges_South |移植：相同 |
| `0x596786` | `1006A9C0` | MapSeedClass_DialogFunc_SurpriseMe | MapSeedClass_DialogFunc_SurpriseMe |移植：`rmg/randomize.rs` `randomize_from_combos` |
| `0x596C81` | `1006A940` | MapSeedClass_DialogFunc_GetData | MapSeedClass_DialogFunc_GetData |移植：盒子是`RmgOptions::urban_areas`本身（`toggle_urban_areas`）|
| `0x5971EA` | `1006A980` | MapSeedClass_DialogFunc_SetData | MapSeedClass_DialogFunc_SetData |移植：相同；对话框绘制字段 |
| `0x596FFE` | `1006ACF0` | RMG_EnableArchipelago |移植：`ui/skirmish_shell/state/random_map_setup.rs` 列表 |
| `0x5970EA` | `1006AD10` | RMG_EnableDesert | RMG_EnableDesert |移植：相同 |
| `0x5982D5` | `1006ABF0` | MapSeedClass_LoadFromINI | MapSeedClass_LoadFromINI | MapSeedClass_LoadFromINI移植：`rmg/settings.rs`，锁存于`app/frontend/skirmish_session.rs` |
| `0x598FB8` | `1006ABD0` | MapSeedClass_Generate_UrbanAreas | MapSeedClass_Generate_UrbanAreas移植：`rmg/pipeline.rs` 阶段`UrbanAreas`、`rmg/phases/urban_areas.rs` `run` |
| `0x5A5C6A` | `1006AA90` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNE | MapSeedClass_Generate_PlacePavedRoads_RoadEndNE |移植：`urban_areas.rs` `place_paved_roads` |
| `0x5A5D6F` | `1006AAC0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSW | MapSeedClass_Generate_PlacePavedRoads_RoadEndSW |移植：相同 |
| `0x5A5F6A` | `1006AAA0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNW | MapSeedClass_Generate_PlacePavedRoads_RoadEndNW |移植：`urban_areas.rs` `place_north_south_road` |
| `0x5A6464` | `1006AAB0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSE |移植：相同 |
| `0x5A65CA` | `1006ABA0` | MapSeedClass_Generate_PlaceUrbanStructures_Start | MapSeedClass_Generate_PlaceUrbanStructures_Start |移植：`urban_areas.rs` `place_structures` |
| `0x5A6619` | `1006AB70` | MapSeedClass_Generate_PlaceUrbanStructures_Loop | MapSeedClass_Generate_PlaceUrbanStructures_Loop |移植：相同 |
| `0x5A66B0` | `1006AB90` | MapSeedClass_Generate_PlaceUrbanStructures_SanityCheck | MapSeedClass_Generate_PlaceUrbanStructures_SanityCheck |移植：相同 |
| `0x5A6998` | `1006AAD0` | MapSeedClass_Generate_PlaceUrbanFoots | MapSeedClass_Generate_PlaceUrbanFoots移植：`urban_areas.rs` `place_foots` |

`0x5FED00` (OverlayTypeClass_GetRadarColor, `1006ACC0`) 不是该链的一部分；参见[remaining work](ares-remaining.md)。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `map/rmg/phases/urban_areas.rs` 端口 gamemd 的城市通行证，库存生成从不调用：`0x005A5020`（驱动程序）、`0x005A5360`（区域增长）、`0x005A7640`（边界）、`0x005A5B50`（道路，包括 `0x005A6D80`、`0x005A7070`、`0x005A76E0` 和 `Tile_Is_Median @ 0x00486730`）、`0x005A6510`（结构）、 `0x005A6920`（脚），`0x005A78D0` 和`0x005A7B40`（广场）。 `AreaIsPavedClear @ 0x005A7250` 的覆盖字节位于`phases/area.rs` 中。
- 城市交换机是`RmgOptions::urban_areas`，写入种子为`UrbanAreas=`（VERA密钥），因此启动再生和每个网络对等点都会生成相同的地图。没有密钥的种子需要`GenerateUrbanAreas=`。
- 城市建筑、步兵和车辆在桥梁小屋和科技建筑之后作为中立实体被排放；每个构造函数都是一个 `RmgConstructionPhase::UrbanAreas` 跟踪行，作为一个场景单词回放。他们遵循 VERA 自己的城镇（`phases/urban.rs`、`VeraUrban=`），这是一个可能在同一张地图上运行的单独扩展。
- `rules/native_processing.rs` `registers_urban_type` 回答类型查找； `rmg/tech_catalog.rs` `resolve_ares_urban` 解析了这些列表，其中有来自艺术 `Foundation=` 的足迹，如科技大楼。
- 该对话框的城市区域框是位于 Ares 资源矩形的`RandomMapSetupControl::UrbanAreas5000`，以及`GUI:UrbanAreas` 和`STT:RMGUrbanAreas`。 VERA 的高级视图将其第七个滑块放在那里，因此该框仅显示在基本视图中。

## 残差 <a id="residuals"></a>

- Ares 将`0x005A5020` 与ESI 称为`this`。 `0x598FB8` ESI 是刚刚删除的自由循环区域 (`operator new(0x50)`)，因此城市计数`+0x60` 是从该块之后的堆内存中读取的。 VERA 读取`MapSeed+0x60` (UrbanPresence)，即接收者 Ares 的源名称。使用该接收器，土路分支（`0x005A89D0`、`0x005A82E0`、`0x005A8720`）是无法到达的：存在 0 给出的目标为 0，任何其他存在都采用城市分支。因此，山区地图（按其范围划分为“城市存在”0）和任何其他滚动存在为 0 的地图都不会出现城市区域。频率：每个城市地图；在本机Ares中，计数未定义。
- Ares的脚挑引出了整个过程的主流。对话框的预览也是如此。启动再生会抽出一个以比赛种子为种子的主流，就像 VERA 的启动为 Main 种子一样，但比赛自己的主流不会继续超过这些抽签。效果：发布后主要抽奖（演示）与原版的脚数有所偏移。
- 一个没有类型的 `[Urban]` 脚名会给原生 Ares 留下一个 null 对象，在面向绘制（崩溃）后在第一个符合条件的单元格取消引用；维拉花费同样的平局并跳过那只脚。
- 至于科技建筑（Generate 持有 ScenarioInit），建筑和步行 `Put` 会在本地大门之后成功。脚在单元中心 `Put` 使用的子单元 0 处发射。
- 结构门读取开始前最后一次完全重新计算的岩石地类型；后来的邮票不会刷新它，就像原生的那样。
- 该复选框被绘制为 shell 的所有者绘制复选框； Ares 的对话框资源需要一个平面 Win32 框 (`BS_AUTOCHECKBOX | BS_FLAT`)。与本机一样，切换它既不会重新滚动也不会使预览无效，因此切换后使用地图会保留之前的预览，同时启动会使用新值重新生成。
- Native Ares 保持切换进程是全局的，因此它的网络对等体可以不同意； VERA 的种子密钥使它们保持同步，有效的网络摘要 (`map::source::effective_network_map_digest`) 覆盖了它。
- 就建筑物而言，城市步行建设者每人收取一个场景词（TechnoClass `0x006F3254`）。步兵（`0x00517A50`、`0x00517CC0`）、单位（`0x007353C0` 及其直接被调用者）和步兵（`0x004D31E0`）构造函数不绘制任何其他内容；未跟踪脚 `Put` 路径（`0x0051DFF0`、`0x004D7170`）进行平局。
