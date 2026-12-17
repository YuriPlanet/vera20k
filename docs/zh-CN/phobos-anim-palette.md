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

原生格子抽屉判定（`UseCellLightConvert`，`0x004231FB`）先于 AltPalette（`0x004232E2`）执行。使用格子抽屉的动画保留该色盘，不会选择或上报 AltPalette 配色；其图集键固定在 `AnimCell` 上下文中，所属方颜色为 0。建筑槽动画与自由动画使用相同的所属方→调用者→默认配色选择，有所属方时以建筑作为所属方。

## TheaterPalette

`TheaterPalette=` 设置 Phobos 的 `UseCellLightConvert` 标志：动画改用地形/气候色盘绘制，而不再走全局 `ANIM.PAL`/配色路径。地形平铺动画默认 `yes`（Phobos `TileAnimDrawer` 钩子 `0x47DA74`），其他动画默认 `no`（构造钩子 `0x4226F6`）。显式的 `TheaterPalette=yes` 或 `no` 会覆盖该动画类型的默认值，并在动画运行期间刷新（`0x424807`）。

该标志优先于 `AltPalette`、显式 remap 与 `ShouldUseCellDrawer`，但原生 `IsVeins=yes` 分支保持更高优先级。VERA 既有的 `IsVeins` 色盘分支仍是已记录的休眠残余；`TheaterPalette` 不会覆盖它。图集预注册键时，以及自由动画与建筑槽动画绘制时，使用同一有效抽屉判定，覆盖 `ShouldUseCellDrawer=no` 搭配 `TheaterPalette=yes` 以及反向组合。该 ART 键仅在 Phobos 开启时读取；仅出现 ART 层的 `TheaterPalette` 键会自动开启 Phobos 开关，而显式的 `[General] Phobos=no` 使其保持休眠。