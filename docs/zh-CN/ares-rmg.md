---
layout: default
title: "可选的 Ares 随机地图生成器扩展"
lang: zh-CN
---

# 可选的 Ares 随机地图生成器扩展

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Ares 3.0（`Misc/RMG.cpp`）加宽了随机地图对话框，给生成的地图加上城区，并修掉三个生成器缺陷。凡是会加载 Ares.dll 的情形，每个构建都会执行这套改动：游戏按 Ares 方式读取，即选中的 mod 随附 `ares.mix`，或把 [Ares 设置](ares.md#the-ares-setting) 打开。其他游戏忽略下面的键，保留原版对话框与生成器。

```ini
; RMGMD.INI，仅在进程第一次读取 RMGMD.INI 时读取
[General]
GenerateUrbanAreas=no   ; “Urban Areas”勾选框的初始值

[Urban]
Structures=CABUNK01,CABUNK02,CAARMY01,CAARMY02,CAARMY03,CAARMY04,CACHIG03,CANEWY01,CANEWY14,CANWY09,CANWY26,CANWY25,CATEXS07
Infantry=CIV1,CIV2,CIV3,CIVA,CIVB,CIVC
Vehicles=TRUCKA,TRUCKB,COP,EUROC,SUVW,SUVB,FTRK,AMBU
```

列表只按逗号切分（`VectorNames::Tokenize`）：空项会被丢掉，空格则留在名称里。原版 `RMGMD.INI` 不设置这些键，因此采用上面的默认值。

## 它做什么

- 地形列表以 Archipelago 开头，theater 列表在 Snow 之后加上 Desert；VERA 的 Urban 排在它们之后。
- “Urban Areas”勾选框用于开启城区。Surprise Me 先从列出的条目里选地形、再选 theater，用一次原始 Main 随机数的低位设置该勾选框，其余照原版抽取。
- 勾选之后，生成的地图会在区域重置完成后紧接着最多尝试十次城区。每次会长出一片 100 到 2000 格的铺装街区，先铺东西向道路，再铺南北向道路（带十字路口与中央隔离带），在铺装地面上放置中立 `[Urban] Structures`、一到五个中立 `[Urban]` 步兵或车辆，以及铺装广场。
- 修复项：除最后一项外，只在按 Ares 方式读取的游戏中生效；最后一项所有游戏都会采用。
  - 长大于宽的低架桥面在放置时不再经过 `ValidateLowBridgeDeckArea`。
  - 桥梁与城区道路的末端始终取路端块；那个可能换成直路段的抛硬币不再抽。
  - 没有 `[General] Medians=` 的 theater（SNOWMD.INI）读图块集 71，即它自己的铺装道路位。这也会改变每张雪地地图（无论是否生成）的 Pave LAT 豁免。

## 钩子

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| `0x545904` | `1006A920` | IsometricTileTypeClass_CreateFromINIList_MediansFix | 已移植：`map/theater.rs` `medians_ordinal` |
| `0x58FA51` | `1006ADB0` | RMG_PlaceWEBridge | 已移植：`rmg/phases/bridge_deck.rs` `unvalidated_axis` |
| `0x58FE7B` | `1006AD90` | RMG_PlaceNSBridge | 已移植：同上 |
| `0x58FBDD` | `1006AD50` | RMG_FixPavedRoadEnd_Bridges_East | 已移植：`bridge_deck.rs` `stamp_end` |
| `0x58FCC6` | `1006AD80` | RMG_FixPavedRoadEnd_Bridges_West | 已移植：同上 |
| `0x59000E` | `1006AD60` | RMG_FixPavedRoadEnd_Bridges_North | 已移植：同上 |
| `0x5900F7` | `1006AD70` | RMG_FixPavedRoadEnd_Bridges_South | 已移植：同上 |
| `0x596786` | `1006A9C0` | MapSeedClass_DialogFunc_SurpriseMe | 已移植：`rmg/randomize.rs` `randomize_from_combos` |
| `0x596C81` | `1006A940` | MapSeedClass_DialogFunc_GetData | 已移植：该勾选框就是 `RmgOptions::urban_areas` 本身（`toggle_urban_areas`） |
| `0x5971EA` | `1006A980` | MapSeedClass_DialogFunc_SetData | 已移植：同上；由对话框绘制该字段 |
| `0x596FFE` | `1006ACF0` | RMG_EnableArchipelago | 已移植：`ui/skirmish_shell/state/random_map_setup.rs` 的列表 |
| `0x5970EA` | `1006AD10` | RMG_EnableDesert | 已移植：同上 |
| `0x5982D5` | `1006ABF0` | MapSeedClass_LoadFromINI | 已移植：`rmg/settings.rs`，锁存在 `app/frontend/skirmish_session.rs` |
| `0x598FB8` | `1006ABD0` | MapSeedClass_Generate_UrbanAreas | 已移植：`rmg/pipeline.rs` 的 `UrbanAreas` 阶段、`rmg/phases/urban_areas.rs` 的 `run` |
| `0x5A5C6A` | `1006AA90` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNE | 已移植：`urban_areas.rs` `place_paved_roads` |
| `0x5A5D6F` | `1006AAC0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSW | 已移植：同上 |
| `0x5A5F6A` | `1006AAA0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndNW | 已移植：`urban_areas.rs` `place_north_south_road` |
| `0x5A6464` | `1006AAB0` | MapSeedClass_Generate_PlacePavedRoads_RoadEndSE | 已移植：同上 |
| `0x5A65CA` | `1006ABA0` | MapSeedClass_Generate_PlaceUrbanStructures_Start | 已移植：`urban_areas.rs` `place_structures` |
| `0x5A6619` | `1006AB70` | MapSeedClass_Generate_PlaceUrbanStructures_Loop | 已移植：同上 |
| `0x5A66B0` | `1006AB90` | MapSeedClass_Generate_PlaceUrbanStructures_SanityCheck | 已移植：同上 |
| `0x5A6998` | `1006AAD0` | MapSeedClass_Generate_PlaceUrbanFoots | 已移植：`urban_areas.rs` `place_foots` |
| `0x5FED00` | `1006ACC0` | OverlayTypeClass_GetRadarColor | 已移植：`render/overlay_atlas.rs` `compute_overlay_radar_colors`（在局内雷达与随机地图预览中对每一帧都返回 `OverlayTypeClass::RadarColor`；`CellClass::GetRadarColor` 的泰伯利亚 `CellAnim` 分支不经过 `0x5FED00`） |

## VERA20K 的归属

- `map/rmg/phases/urban_areas.rs` 移植的是 gamemd 的城区流程，原版生成器从不调用它：`0x005A5020`（驱动）、`0x005A5360`（区域生长）、`0x005A7640`（边界）、`0x005A5B50`（道路，含 `0x005A6D80`、`0x005A7070`、`0x005A76E0` 与 `Tile_Is_Median @ 0x00486730`）、`0x005A6510`（建筑）、`0x005A6920`（步兵）、`0x005A78D0` 与 `0x005A7B40`（广场）。`AreaIsPavedClear @ 0x005A7250` 的覆写字节位于 `phases/area.rs`。
- 城区开关是 `RmgOptions::urban_areas`，以 `UrbanAreas=`（VERA 自己的键）写进种子，因此启动时的重新生成与每个网络对端都会产出同一张地图。种子里没有该键时，则取 `GenerateUrbanAreas=`。
- 城区建筑、步兵与车辆作为中立实体，在桥梁小屋和科技建筑之后生成；每个构造都在 `RmgConstructionPhase::UrbanAreas` 下留一条轨迹，重放时各占一个 Scenario 字。它们与 VERA 自己的城镇（`phases/urban.rs`、`VeraUrban=`）是两套独立扩展，可能同时出现在一张地图上。
- `rules/native_processing.rs` 的 `registers_urban_type` 负责类型查找；`rmg/tech_catalog.rs` 的 `resolve_ares_urban` 负责解析这些列表，足迹取自美术的 `Foundation=`，与科技建筑相同。
- 对话框的城区勾选框是 `RandomMapSetupControl::UrbanAreas5000`，位于 Ares 的资源矩形上，文本键为 `GUI:UrbanAreas` 与 `STT:RMGUrbanAreas`。VERA 的高级视图把第七个滑块放在那里，所以这个勾选框只在基本视图里出现。

## 残留

- Ares 调用 `0x005A5020` 时把 ESI 当作 `this`。而在 `0x598FB8` 处，ESI 指向自由循环刚刚删除的区域（`operator new(0x50)`），于是城区计数 `+0x60` 是从该块之后的堆内存里读出来的。VERA 读的是 `MapSeed+0x60`（UrbanPresence），也就是 Ares 源码点名的那个接收者。换成这个接收者后，土路分支（`0x005A89D0`、`0x005A82E0`、`0x005A8720`）就不可达了：presence 为 0 时目标数为 0，其他任何 presence 都走城区分支。因此山地地图（按取值范围 presence 为 0）以及其他任何摇出 presence 0 的地图都不会有城区。频率：每张城区地图；原生 Ares 里这个计数本身是未定义的。
- Ares 抽取步兵用的是进程的 Main 随机流，对话框预览也是如此。启动时的重新生成会抽取一条以对局种子播种的 Main 流（VERA 的启动也这样给 Main 播种），但对局自己的 Main 流不会在这些抽取之后接着走。影响：启动之后（表现层）的 Main 抽取会比原生偏掉步兵数那么多。
- `[Urban]` 里若有某个步兵名不对应任何类型，原生 Ares 会留下空对象，并在朝向抽取之后的第一个合格格子上解引用它（崩溃）；VERA 消耗同样的抽取，然后跳过这个步兵。
- 建筑与步兵的 `Put` 在通过原生门控后即视为成功，与科技建筑相同（Generate 期间持有 ScenarioInit）。步兵生成在子格 0，也就是 `Put` 使用的格中心。
- 建筑的门控读的是起点生成之前最后一次完整重算得到的 Rock 地形类型；之后的盖印不会刷新它，与原生一致。
- 勾选框按外壳的自绘复选框绘制；Ares 的对话框资源要的是扁平的 Win32 框（`BS_AUTOCHECKBOX | BS_FLAT`）。切换它既不会重新摇图也不会让预览失效，与原生一致，所以切换后点“Use Map”仍沿用旧预览，而启动时才用新值重新生成。
- 原生 Ares 把这个开关保存在进程全局，因此它的网络对端可能彼此不一致；VERA 把它写进种子键让各方同步，实际生效的网络摘要（`map::source::effective_network_map_digest`）也覆盖了它。
- 城区步兵的构造各计一个 Scenario 字（TechnoClass `0x006F3254`），与建筑相同。Infantry（`0x00517A50`、`0x00517CC0`）、Unit（`0x007353C0` 及其直接调用者）与 Foot（`0x004D31E0`）的构造函数不再抽取别的东西；步兵的 `Put` 路径（`0x0051DFF0`、`0x004D7170`）未就抽取行为做过追踪。
