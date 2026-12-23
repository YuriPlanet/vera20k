---
layout: default
title: "可选的 Phobos 放置预览"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 放置预览

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这个 Phobos 功能在每个构建中都包含。游戏规则带相应键时，它会在放置网格上绘制建筑美术。该功能对应 Phobos `BuildingTypeExt` 的放置字段及其两个钩子：`TacticalClass_DrawPlacement_PlacementPreview @ 0x6D528A`（`src/Ext/BuildingType/Hooks.cpp`）与 `CellClass_Draw_It_SetPlacementGridTranslucency @ 0x47EFAE`。

预览需要三个开关同时打开：规则全局 `[AudioVisual] PlacementPreview=yes`、客户端 `[Phobos] ShowPlacementPreview=yes`，以及建筑类型自身的 `PlacementPreview=yes`（默认 yes）；并且 Phobos 在该局中运行（[Phobos](phobos.md#the-phobos-switch)）。

```ini
[Phobos]                          ; RA2MD.INI，导入 VERA.INI
ShowPlacementPreview=yes          ; 源码默认 yes

[AudioVisual]
PlacementPreview=no               ; 源码默认 no
PlacementPreview.Translucency=75  ; 0|25|50|75，默认 75
PlacementGrid.Translucency=0      ; 0|25|50|75，默认 0
PlacementGrid.TranslucencyWithPreview= ; 默认 = PlacementGrid.Translucency

[SOMEBUILDING]
PlacementPreview=yes                    ; 默认 yes
PlacementPreview.Shape=                 ; .shp 名称，`~~~` 取地形后缀
PlacementPreview.ShapeFrame=            ; 整数；默认 0，或建造动画的最后一帧
PlacementPreview.Offset=0,-15,1         ; X,Y,Z，单位 leptons（X/Y 为像素）
PlacementPreview.Remap=yes              ; 默认 yes
PlacementPreview.Palette=               ; 调色板文件名（按原样书写），Remap=no 时使用
PlacementPreview.Translucency=          ; 0|25|50|75；未设置继承全局
```

上面的 b36 名称取代了旧的 `BuildingPlacementGrid.TranslucentLevel`、`BuildingPlacementPreview.DefaultTranslucentLevel`、`PlacementPreview.Show` 与 `PlacementPreview.TranslucentLevel`。只读取 b36 键。`ShowBuildingPlacementPreview` 同样被 `ShowPlacementPreview` 取代。

## 不依赖 Phobos 的预览

玩家可以为任何游戏（包括原版）打开此预览：在选项的 **实验性 → 建筑放置半透明预览** 中勾选，并启用 **启用实验性玩法与界面（总开关）**（`VERA.INI` 中的 `[VERA] ExperimentalMaster=yes` 与 `[VERA] PlacementPreview=yes`）。它默认关闭，且只改变该玩家自己看到的画面。

它绘制与下文相同的图像，不透明度为 50%，除非该类型或正在生效的 Phobos 预览另有设定；建筑无法放置时图像会变红。设为 `PlacementPreview=no` 的类型仍不显示预览。若 Phobos 也绘制其预览，则只有一个虚影，并带红色提示。

打开此选项时，有三类建筑使用与下文不同的美术：

- 没有自身美术的围墙使用其 `ToOverlay=` 覆盖物的美术。
- `Buildup=` 指向自身主体 SHP 的建筑（例如某些带动画的闸门）显示主体的第 0 帧，而不是该 SHP 的中间帧。建筑升级则显示下一条所述的帧。
- 没有单独建造动画的建筑升级（`PowersUpBuilding=`）使用 `Image=` 指定的动画。预览显示循环重新开始时的帧，通常是 `LoopStart=`。只播放一次或来回播放的动画显示首帧。倒放动画从另一端开始播放和循环。`PlacementPreview.ShapeFrame=` 仍然优先。预览不会切换到 `Next=` 指定的后续动画。

使用 `Picture=` 绘制的建筑不适用以上各项。

## 测试场景

`tests/maps/phobos-placement-preview.map` 是一张交互场景地图：玩家有 MCV，`GAPOWR` 通过 `PlacementPreview.Translucency=25` 覆盖全局值。展开 MCV 后放置 `GAPOWR`，应看到 75% 不透明度的建筑虚影（全局为 50%），客户端开关打开时网格为 75% 不透明度。地图由 tint 场景派生，不由 `tools.scale_map` 生成；详见 `tests/maps/phobos-placement-preview.md`。

## 图像与调色板

`PlacementPreview.Shape` 指定一个 SHP；名称中的 `~~~` 会替换为当前地形扩展名，缺少 `.shp` 时自动补上，与 `TheaterSpecificSHP::Read` 一致。没有可用的 Shape 时，改用建筑的 `Buildup=` SHP 的 `Frames / 2 - 1` 帧（阴影半部分之前的最后一个建造帧）；没有建造动画则用主体 SHP 的第 0 帧。`PlacementPreview.ShapeFrame=` 可覆盖该帧。

`Remap=yes`（默认）使用地形单位调色板加放置阵营的色带绘制，与建筑绘制器一致。`Remap=no` 在 `PlacementPreview.Palette=` 能加载时使用它，否则用单位调色板。Shape 或 Palette 缺失时按上面的规则回退。

预览以 `Cell2Coord(cell, floor + Offset.Z)` 投影到屏幕后的位置为中心，再按 `Offset.X/Y` 像素平移。这里的单元格是地基原点：钩子的 `0x88095C` 中心加 `0x880960` 偏移等于 `tools/spatial_oracle/placement_render.py` 记录的标记原点，也就是 VERA 已在计算的 `BuildingPlacementPreview.rx/ry`。其半透明度取每类型的值，否则取 `[AudioVisual] PlacementPreview.Translucency`。

## 网格与绘制

`PlacementGrid.Translucency` 在放置建筑时生效。当 `PlacementPreview` 与 `ShowPlacementPreview` 都打开时，`PlacementGrid.TranslucencyWithPreview` 会取代它——即使当前建筑设了 `PlacementPreview=no`（原生网格钩子不查类型）。取值沿用原生 0/25/50/75 映射（0 = 不透明，25 = 75% 不透明度，50 = 50%，75 = 25%）。

残影在放置趟中于 PLACE 单元格之后，经现有的 alpha 混合表面材质提交。对 SHP 只上传实际绘制的那一帧，并按对局缓存，键为类型、作者指定的 Shape/ShapeFrame/Palette 与放置阵营颜色。

## VERA20K 的归属

- `rules/phobos_placement_preview.rs` —— `Translucency` 取值（经共享的动画半透明度表）与 `[AudioVisual]` 全局项。
- `rules/object_type.rs` —— 每个 BuildingType 的 `PlacementPreview*` 字段。
- `rules/ruleset.rs` —— 不可变投影与配置哈希。
- `app/persistence/phobos_settings.rs` —— `[Phobos]` 客户端开关。
- `app/presentation/placement_preview.rs` —— SHP/调色板解析、缓存与屏幕坐标。单位调色板来自地形所有者（`map::theater::load_theater_unit_and_iso_palettes`），建造动画文件来自 `render::sprite_atlas::buildup_shp_candidates`。
- `app/presentation/render/build_instances.rs` / `draw_passes.rs` —— 网格 alpha 与预览趟。

## 残留

- 预览在 `Remap=yes` 时使用地形单位调色板；若某建筑的原生绘制器会另选额外的建筑调色板，这里不复现。
- 楼层高度取放置单元格的有符号层级；桥面与特殊的高度校正单元格不做单独查询。
- `ShapeFrame` 会被钳制到所加载 SHP 的最后一帧；原生钳制允许超出最后一帧一帧。
- 建筑升级的虚影画在放置单元格；安装后的升级则画在宿主建筑的原点，再按宿主的 `PowerUpNLocXX=`/`PowerUpNLocYY=` 平移，因此两者可能相差几个单元格。
- 残影只绘制主体/建造动画图像；围兜、建筑动画、阴影与内嵌阴影都不属于放置预览。
- 客户端开关默认跟随源码（`yes`）；UI 文档写的是 `no`。规则全局仍默认 `no`，所以两者都要打开。
- gamemd 在 `0x6D528A` 钩子之后才绘制墙体自动填充标记（`0x6D5730`/`0x6D59D0`/`0x6D5C50`）；VERA 在每个 PLACE 单元格之后绘制预览，只有放置墙体时才有差异。
- 目前还没有测试用原生输出校验预览图像、帧或调色板选择。有一项基于零售文件的测试检查玩家可建造的每座建筑在每种地形中都有预览。
