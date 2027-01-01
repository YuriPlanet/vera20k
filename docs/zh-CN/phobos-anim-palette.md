---
layout: default
title: "动画色盘与光照增强"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 动画色盘与光照增强

当本局启用 Phobos（`[General] Phobos=yes`、选项设置，或游戏数据中出现 Phobos 专用键）时读取以下键。Phobos 关闭时，动画保持原版色盘、光照和绘制顺序。

在 `artmd.ini` 中：

```ini
[Animation]                         ; AnimationType
AltPalette.ApplyLighting=no         ; 布尔，默认 no
AltPalette.UseInvokerFallback=      ; 布尔；未设置时继承 [AudioVisual]
TheaterPalette=                     ; 布尔；地形动画默认 yes，其他默认 no
```

在 `rulesmd.ini` 中：

```ini
[AudioVisual]
AnimRemapDefaultColorScheme=        ; [Colors] 条目名；默认第一个条目
AnimRemapUseInvokerFallback=no      ; 布尔，默认 no
```

## AltPalette 配色

`AltPalette=yes` 的动画改用其所属方的配色绘制，不再绘制在战争迷雾之上：Phobos 将单行 N1 配色 Convert 提升为 53 行（`0x0068C4C4`），使其与 53 行所属方配色一样采样格子的光照和迷雾。Phobos 关闭时原版 `AltPalette=` 行为不变。

配色按 Phobos `AnimClass_DrawIt_AltPalette`（`0x004232E2`）的顺序选择：

1. 动画有所属方时，使用所属方的 `[Colors]` 条目；
2. 否则，若启用调用者回退，使用缓存的 `InvokerHouse`；每个动画类型的 `AltPalette.UseInvokerFallback=` 覆盖全局 `[AudioVisual] AnimRemapUseInvokerFallback=no`；
3. 否则使用 `[AudioVisual] AnimRemapDefaultColorScheme=`，默认为 `[Colors]` 的第一个条目。名称匹配不区分大小写并去除首尾空格；空白、未知或越界名称回退到第一个条目。

动画若已有显式 `AnimRemap=` 或建筑附着配色，仍优先使用原 remap；AltPalette 只补充原本没有 remap 的动画。有所属方且使用原生 `NO_REMAP` 配色（例如 Neutral 或 Civilian）时仍保留 `NO_REMAP`，不会被视为无所属方。只有无所属方的动画，在经过调用者回退之后才使用 `AnimRemapDefaultColorScheme=`。`AltPalette.ApplyLighting=yes` 选择 Phobos 的受光 N53 奇偶位（`ColorScheme::Array` 中 `+1`）；VERA 用地图格子的配色 RGB 配置表示，默认保持中性配置，两者均使用 53 行 Convert 和格子亮度。

地形色盘的优先级高于 `AltPalette`。如果建筑动画既不使用建筑配色，也不使用地形色盘，`AltPalette=yes` 会采用 `AnimRemapDefaultColorScheme` 指定的配色。建筑动画没有单独的所属方或触发者，因此建筑被占领或心灵控制后，这个默认配色保持不变。

## TheaterPalette

启用 Phobos 后，`TheaterPalette=yes` 会使用动画实际所在格的地形色盘和光照。地形格动画默认为 `yes`，其他动画默认为 `no`。在 ART 中显式设置该项可以覆盖默认值，也可以在自动模式下启用 Phobos。若在 `[General]` 中设置了 `Phobos=no`，该项就不会生效。

建筑动画默认采用 `ShouldUseCellDrawer=yes`，继承建筑所属方的配色。省略 `TheaterPalette` 或将其设为 `no` 时，动画会保留该配色。例如，启用 Phobos 后，发电厂的 `ActiveAnim` 仍会在每一帧显示所属方的颜色。通过 `Next` 切换到后续动画时，会使用后续动画自身的色盘设置。

### IsVeins 和 Tiled

设置 `IsVeins=yes` 后，建筑动画和独立动画都会使用本地玩家的配色。该项的优先级高于 `TheaterPalette`、显式颜色重映射、建筑配色和 `AltPalette`。动画采用其所在格的常规亮度。若设置了 `UseNormalLight=yes`，亮度值则固定为 1000。

设置 `Tiled=yes` 后，每个平铺单元都使用 `ANIM.PAL`。如果 Phobos 已加载 `CustomPalette`，则使用该自定义色盘。平铺时仍保留上述亮度。
