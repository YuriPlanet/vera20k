---
layout: default
title: "可选的 Phobos 放置预览"
lang: zh-CN
---

# 可选的 Phobos 放置预览 <a id="optional-phobos-placement-preview"></a>

[English](../phobos-placement-preview.md) · **简体中文** · [Deutsch](../de/phobos-placement-preview.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，在放置网格上绘制建筑物的艺术作品。该功能遵循 Phobos `BuildingTypeExt` 放置字段及其两个挂钩：`TacticalClass_DrawPlacement_PlacementPreview @ 0x6D528A` (`src/Ext/BuildingType/Hooks.cpp`) 和 `CellClass_Draw_It_SetPlacementGridTranslucency @ 0x47EFAE`。

预览一次需要三个开关：规则全局`[AudioVisual] PlacementPreview=yes`、客户端[Phobos] ShowPlacementPreview=yes和建筑类型自己的PlacementPreview=yes（默认是）。

```ini
[Phobos]                          ; RA2MD.INI, imported into VERA.INI
ShowPlacementPreview=yes          ; source default yes

[AudioVisual]
PlacementPreview=no               ; source default no
PlacementPreview.Translucency=75  ; 0|25|50|75, default 75
PlacementGrid.Translucency=0      ; 0|25|50|75, default 0
PlacementGrid.TranslucencyWithPreview= ; default = PlacementGrid.Translucency

[SOMEBUILDING]
PlacementPreview=yes                    ; default yes
PlacementPreview.Shape=                 ; .shp name, `~~~` takes the theater suffix
PlacementPreview.ShapeFrame=            ; integer; default 0, or the buildup's last frame
PlacementPreview.Offset=0,-15,1         ; X,Y,Z leptons (X/Y are pixels)
PlacementPreview.Remap=yes              ; default yes
PlacementPreview.Palette=               ; palette file name (as written) used when Remap=no
PlacementPreview.Translucency=          ; 0|25|50|75; unset inherits the global
```

上面的 b36 名称取代了旧的 `BuildingPlacementGrid.TranslucentLevel`、`BuildingPlacementPreview.DefaultTranslucentLevel`、`PlacementPreview.Show` 和 `PlacementPreview.TranslucentLevel`。仅读取 b36 键。 `ShowBuildingPlacementPreview` 同样被`ShowPlacementPreview` 取代。

## 图像和调色板 <a id="image-and-palette"></a>

`PlacementPreview.Shape` 命名一个 SHP；名称中的`~~~` 将替换为活动剧院分机，并且`.shp` 会在缺失时附加，以匹配`TheaterSpecificSHP::Read`。如果没有可用的形状，建筑物的`Buildup=` SHP 将在`Frames / 2 - 1`（其阴影部分之前的最后一个构建框架）使用；如果没有堆积，则使用主体 SHP 的框架 0。 `PlacementPreview.ShapeFrame=` 覆盖该框架。

`Remap=yes`（默认）使用剧院单元调色板加上放置房屋的色带进行绘制，就像建筑抽屉一样。 `Remap=no` 加载时使用`PlacementPreview.Palette=`，否则使用单位调色板。丢失的形状或调色板会完全按照上面的方式回落。

预览以`Cell2Coord(cell, floor + Offset.Z)` 投影到屏幕上为中心，然后移动`Offset.X/Y` 像素。该单元格是基础原点：钩子的`0x88095C` 中心加上`0x880960` 偏移量等于`tools/spatial_oracle/placement_render.py` 记录的标记原点，这与VERA 已经计算出的`BuildingPlacementPreview.rx/ry` 相同。它的半透明度是每个类型的值，否则`[AudioVisual] PlacementPreview.Translucency`。

## 网格和绘图 <a id="grid-and-drawing"></a>

`PlacementGrid.Translucency` 在放置建筑物时适用。当`PlacementPreview` 和`ShowPlacementPreview` 都打开时，`PlacementGrid.TranslucencyWithPreview` 会替换它，即使当前构建设置了`PlacementPreview=no`（本机网格挂钩不参考该类型）。这些值使用本机 0/25/50/75 映射（0 = 不透明，25 = 75% 不透明度，50 = 50%，75 = 25%）。

在放置过程中的 PLACE 单元之后，通过现有的 alpha 混合表面材料提交重影。条带缓存按匹配进行，并按类型、创作的形状/调色板和放置房屋颜色进行键控。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_placement_preview.rs` — `Translucency` 值（通过共享动画半透明度表）和 `[AudioVisual]` 全局变量。
- `rules/object_type.rs` — 每个 BuildingType `PlacementPreview*` 字段。
- `rules/ruleset.rs` — 不可变的投影和配置哈希。
- `app/persistence/phobos_settings.rs` — `[Phobos]` 客户端切换。
- `app/presentation/placement_preview.rs` — SHP/调色板分辨率、缓存和屏幕点。单元调色板来自剧院所有者 (`map::theater::load_theater_unit_and_iso_palettes`)，构建文件来自`render::sprite_atlas::buildup_shp_candidates`。
- `app/presentation/render/build_instances.rs` / `draw_passes.rs` — 网格 Alpha 和预览通道。

## 残差 <a id="residuals"></a>

- 预览使用剧场单元调色板`Remap=yes`；不会复制其本机抽屉选择单独的额外建筑调色板的建筑。
- 楼层高度来自放置单元的有符号标高；桥面和不寻常的高度校正单元不会单独查询。
- `ShapeFrame` 被固定到加载的 SHP 的最后一帧；原生钳位允许超过最后一帧。
- 幽灵仅绘制身体/堆积图像；围兜、建筑动画、阴影和嵌入阴影不属于放置预览的一部分。
- 客户端交换机默认跟随源（`yes`）； UI 文档显示`no`。全局规则仍然默认为`no`，因此必须启用两者。
- gamemd 在 `0x6D528A` 钩子后面绘制墙壁自动填充标记 (`0x6D5730`/`0x6D59D0`/`0x6D5C50`)； VERA 在每个“放置”单元格之后绘制预览，仅在放置墙壁时有所不同。
- 目前还没有测试将预览图像、框架或调色板选择与零售资产或本机输出进行锚定。
