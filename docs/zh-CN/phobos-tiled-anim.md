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
```

## Tiled.Interval

原版 `Tiled=yes` SHP 动画会沿屏幕向上重复绘制帧，垂直间距等于第 0 帧非透明像素矩形的高度（`SHPStruct::GetFrameBounds`）。Phobos `Tiled.Interval=`（`0x00423654`，位于 `0x00423644` 的 Tiled 分支之后）在取值大于 0 时用整数像素替换该高度；0 和负值仍使用原版第 0 帧矩形高度。自定义间距同时用于行循环和下面的对齐偏移；水平绘制位置、每帧 SHP 偏移、视口裁剪以及平铺绘制顺序保持不变。

该钩子只作用于原生 SHP `Tiled` 分支；voxel 等其他形状和非平铺动画不读取此键。

## Tiled.AlignToCenter

`Tiled.AlignToCenter=yes`（`0x00423660`）改变重复列相对绘制点的位置。原版把首行放在绘制点上方半个间距处（SHP 底部居中），之后每行 Z 递减 `h/2 + h`。设为 `yes` 后，首行直接从绘制点开始（画布中心作为动画实体中心位置），之后每行 Z 只递减 `h`，其中 `h` 是经过 `Tiled.Interval=` 生效后的间距。每帧偏移和水平位置保持数据中的设置；附着动画和自由动画共用同一条平铺绘制路径。

两个键互相独立：`Tiled.Interval=` 改变间距，`Tiled.AlignToCenter=` 决定首行是否以绘制点为中心；两者都要求 `Tiled=yes` 并启用 Phobos。