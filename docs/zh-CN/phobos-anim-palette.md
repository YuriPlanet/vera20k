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

原生格子抽屉判定（`UseCellLightConvert`，`0x004231FB`）先于 AltPalette（`0x004232E2`）执行，而 `IsVeins`（`0x423122`）先于两者。使用格子抽屉的动画保留该色盘，不会选择或上报 AltPalette 配色；其图集键固定在 `AnimCell` 上下文中，所属方颜色为 0。建筑槽动画没有 `AnimClass::Owner`：其构造函数（`0x421EA0`，由 `0x451890` 调用）清零 `+0x180`，槽位创建与 `BuildingClass::ChangeOwner`（`0x448260`）都不会调用 `SetOwnerHouse`（`0x424CA0`）；它也没有调用者，因此 AltPalette 使用 `AnimRemapDefaultColorScheme=`。建筑被占领或心控易主后，其槽位动画不会随之改色。图集预注册与槽位绘制共用同一套色盘键函数，保证预注册键与绘制键一致。

## TheaterPalette

`TheaterPalette=` 设置 Phobos 的 `UseCellLightConvert` 标志（`AnimClass+0x196`）：动画改用地形/气候色盘绘制，而不再走全局 `ANIM.PAL`/配色路径。地形平铺动画默认 `yes`（Phobos `TileAnimDrawer` 钩子 `0x47DA74`）；非平铺动画默认 `no`（构造钩子 `0x4226F6`）。显式的 `TheaterPalette=yes` 或 `no` 会覆盖该动画类型的默认值，并在动画运行期间刷新（`0x424807`）。Phobos 关闭时只保留原版标志：平铺动画走格子抽屉，其余动画仍由 `ShouldUseCellDrawer=` 决定。

建筑槽动画并不附着在格子上，`UseCellLightConvert` 也不是它自身的色盘选择。原版 `BuildingClass::PlayAnim`（`0x451A76`，位于 `0x451890` 内）在 `ShouldUseCellDrawer=` 为真（默认 `yes`）时把建筑配色 Convert 写入 `AnimClass+0xD4`；`AnimClass::DrawIt` 只要 `UseCellLightConvert` 为清，就在 `0x4232A3` 选用 `+0xD4`，且先于 `AltPalette`（`0x4232E2`）。Phobos 的构造钩子只写这个标志，从不清除 `+0xD4`。因此省略或显式 `TheaterPalette=no` 时，原版建筑槽仍停留在建筑配色方案（`AnimScheme`，使用建筑所属方颜色），而不会落到 `ANIM.PAL`；只有显式 `TheaterPalette=yes` 才会把它切到格子的 LightConvert 色盘（`AnimCell`，所属方颜色为 0）与格子光照（`0x423201`）。

`IsVeins=yes` 在该标志之前判定（`0x423122`，`AnimTypeClass+0x355`）。该分支读取 `HouseClass::Player`（`0xA83D4C`）及其 `ColorSchemeIndex`（`+0x16054`），取 `ColorScheme::Array[索引]` 的 `LightConvert`（`0xB054D4`，`+0x30C`），即本地玩家的完整配色方案，并直接跳过 `UseCellLightConvert`、`+0xD4` 与 `AltPalette`。Phobos 不改变该分支，因此 `TheaterPalette=`、`ShouldUseCellDrawer=` 和 `AltPalette=` 都无法覆盖它。除非 `UseNormalLight=yes`，亮度取绘制格子的 common 标量（`0x423170`，`Cell+0x10C`）；`UseNormalLight=yes` 时为 1000。因此建筑槽与自由（非建筑槽）的 `IsVeins=yes` 动画都以 `AnimScheme` 加本地玩家所属方颜色绘制，与建筑或动画的所属方无关。建筑槽动画不是图集准备期间的活体 AnimClass，所以其键会为地图中每个所属方颜色（以及无颜色观察者的 0 号方案）预注册；自由动画的图集覆盖与增量检查读取 `HouseClass::Player` 当前方案，并在本地玩家变化时请求新的图集。

`Tiled=yes` 在所有色盘分支之后判定（`0x423636`，`AnimTypeClass+0x35B`）。每个平铺格子的 blit 都会在 `0x4236F0` 重新加载字面量 `ANIM.PAL` Convert（`[0x87F6C0]`；Phobos 钩子在此替换为 `CustomPalette=`），因此 `TheaterPalette=`、`IsVeins=`、`AltPalette=` 都不会改变 Tiled 动画烘焙的色盘：其图集键固定为 `AnimPalette`、所属方颜色 0。但色盘分支算出的亮度（`[esp+0x38]`）仍作为 `TintColor` 传给平铺绘制，所以 `Tiled=yes` 搭配 `TheaterPalette=yes` 或 `IsVeins=yes` 时保留对应分支的亮度（除非 `UseNormalLight=yes`，否则为 common 标量）。

图集预注册、图集覆盖以及建筑槽与自由动画绘制对所有分支共用同一套色盘键与光照选择，包括 `IsVeins=yes` 及其 Tiled 亮度。该 ART 键仅在 Phobos 开启时读取；仅出现 ART 层的 `TheaterPalette` 键会自动开启 Phobos 开关，而显式的 `[General] Phobos=no` 使其保持休眠。