---
layout: default
title: "Tiled 动画间距与对齐"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Tiled 动画间距与对齐

启用 Phobos 时读取；Phobos 关闭时，`Tiled=yes` 动画保持原版几何。

在 `artmd.ini` 中：

```ini
[Animation]                       ; AnimationType
Tiled.Interval=0                  ; 整数像素；0 或负值保持原版高度
Tiled.AlignToCenter=no            ; 布尔，默认 no
CustomPalette=                    ; AnimType 色盘文件名，例如 axes~~~.pal
```

## Tiled.Interval

原版 `Tiled=yes` SHP 动画会沿屏幕向上重复绘制帧，垂直间距等于第 0 帧非透明像素矩形的高度（`SHPStruct::GetFrameBounds`）。Phobos `Tiled.Interval=`（`0x00423654`，位于 `0x00423644` 的 Tiled 分支之后）在取值大于 0 时用整数像素替换该高度；0 和负值仍使用原版第 0 帧矩形高度。自定义间距同时用于行循环和下面的对齐偏移；水平绘制位置、每帧 SHP 偏移、视口裁剪以及平铺绘制顺序保持不变。

该钩子只作用于原生 SHP `Tiled` 分支；voxel 等其他形状和非平铺动画不读取此键。

## Tiled.AlignToCenter

`Tiled.AlignToCenter=yes`（`0x00423660`）改变重复列相对绘制点的位置。原版把首行放在绘制点上方半个间距处（SHP 底部居中），之后每行 Z 递减 `h/2 + h`。设为 `yes` 后，首行直接从绘制点开始（画布中心作为动画实体中心位置），之后每行 Z 只递减 `h`，其中 `h` 是经过 `Tiled.Interval=` 生效后的间距。每帧偏移和水平位置保持数据中的设置；附着动画和自由动画共用同一条平铺绘制路径。

两个键互相独立：`Tiled.Interval=` 改变间距，`Tiled.AlignToCenter=` 决定首行是否以绘制点为中心；两者都要求 `Tiled=yes` 并启用 Phobos。

## Tiled 色盘

Phobos `AnimTypeExt::LoadFromINI` 无条件读取 `CustomPalette=`（`Ext/AnimType/Body.cpp:81`），`AnimClass_DrawIt_Tiled_Palette` 钩子（`0x004236F0`）将 Tiled 动画使用的色盘 Convert 替换为该动画类型的自定义色盘。该钩子不检查 Ares 开关，也不检查 `IsVeins=`，因此在 Phobos 开启而 Ares 关闭时，`Tiled=yes` 动画（包括 `IsVeins=yes`）都会使用已加载的 `CustomPalette=`。`CustomPalette=` 未设置或文件加载失败时，平铺列回退到 `ANIM.PAL`。Phobos 以 `PaletteMode::Temperate` 构造该色盘（`Ext/AnimType/Body.h:88`），其 `CreateConvert` 创建 53 行 Convert（`Utilities/Constructs.cpp:104-108`），与原版 `ANIM.PAL` 行数相同，因此平铺 PaletteLight 在原版与自定义色盘下都保持 53 行。该选择仅作用于 Tiled 动画类型且 Phobos 开启；图集注册与平铺绘制共用同一 `AnimPalette` 上下文和自定义色盘文件，因此绘制不会请求注册表未准备的键。原始 `CustomPalette=` 名称与 Ares 自定义色盘路径分开保存：该键本身不会自动开启 Phobos 开关，非 Tiled 动画保持 Ares/普通色盘路径，图集条目记录该帧是否使用自定义色盘烘焙。