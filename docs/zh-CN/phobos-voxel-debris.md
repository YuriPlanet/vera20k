---
layout: default
title: "VXL 碎片数量限制与 Voxel 碎片的落水行为"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# VXL 碎片数量限制与 Voxel 碎片的落水行为

所有构建都包含此 Phobos 功能，并通过 Phobos 开关启用：它限制 TechnoType 抛出的 VXL 碎片数量、设定 Voxel 碎片尾迹动画的生成间隔，并让 Voxel 碎片拥有自己的落水与到期行为。

```ini
[TechnoType]                      ; [VehicleTypes]、[AircraftTypes] 或
                                  ; [BuildingTypes] 中的一项
DebrisTypes.Limit=                ; 布尔值，DebrisMaximums 多于一项时默认为 yes
DebrisMinimums=                   ; 整数列表，与 DebrisMaximums 一一对应

[VoxelAnimType]                   ; [VoxelAnims] 中的一项
Trailer.SpawnDelay=               ; 游戏帧，默认 2
ExplodeOnWater=                   ; 布尔值，默认 no
Warhead.Detonate=                 ; 布尔值，默认 no
WakeAnim=                         ; 动画列表，默认取 [General] Wake
SplashAnims=                      ; 动画列表，默认取 [CombatDamage] SplashList
SplashAnims.PickRandom=           ; 布尔值，默认 no
ExtraShadow=                      ; 布尔值，默认 yes
```

## 碎片数量限制

`DebrisMinimums` 与 `DebrisMaximums` 一样，按位置与 `DebrisTypes=` 一一对应：第 *n* 项是第 *n* 种碎片的下限，列表未提供的项按 0 处理。启用 `DebrisTypes.Limit=yes` 后，碎片逻辑对列表只做**一次**遍历：每项在 `[DebrisMinimums[n], DebrisMaximums[n]]` 内取值，若某项会超出剩余总数则只补足剩余部分，随后遍历结束——原版的循环重新开始不再执行，因此任何一种碎片的数量都不会超过它的上限。

`DebrisTypes.Limit` 是 Phobos 的 `Nullable<bool>`：该键缺失时取“`DebrisMaximums` 的项数多于 1”，这让原版只有一项的类型继续走原版的循环选择器。显式写出该键时，无论列表长短都按写入的值生效。

关闭限制时，原版选择器照旧运行：每次访问取一个 `Random__Next()`，抛出 `|next| % (DebrisMaximums[index] + 1)` 个碎片，并在列表末尾回到开头，直到总数用尽。该路径不读取 `DebrisMinimums`。

## 尾迹生成间隔

`Trailer.SpawnDelay` 是碎片飞行期间两次生成 `TrailerAnim=` 之间的帧数。默认值 2 就是原版隔帧生成的节奏；更大的值让尾迹更稀疏，1 表示每帧都生成。非正值按 1 处理。

`TrailerAnim` 本身是原有键：原版没有任何 `[VoxelAnims]` 段写入它，所以原版不会生成尾迹。

## 落水行为

非流星碎片落在低于甲板的水面时会先播放尾迹、再播放水花；`IsMeteor=yes` 的碎片只播放水花。三个键可以改变这一行为：

- `WakeAnim=` 用该类型自己的动画替代 `[General] Wake=`。列表有多项时随机选取一项；只有一项时不消耗随机数；未写入时沿用全局尾迹。
- `SplashAnims=` 用该类型自己的动画列表替代 `[CombatDamage] SplashList=`。`SplashAnims.PickRandom=no` 时播放列表的最后一项，`yes` 时随机选取一项。未写入时保持原版选择：水面取 `SplashList[0]`，流星取最后一项。
- `ExplodeOnWater=yes` 完全跳过尾迹与水花，改为执行陆地上的到期流程：`ExpireAnim=`、伤害范围与闪光。

`none` 与 `<none>` 这类标记会被丢弃，所以写成 `WakeAnim=none` 的列表为空，仍走原版回退；键缺失时列表同样为空。

## 到期弹头

`Warhead.Detonate=yes` 只影响 `Bright=yes` 的到期弹头。此时不再采用“范围伤害 + 闪光”的默认流程，而是在到期坐标完整引爆该弹头：`AnimList=`、闪光与伤害各执行一次。没有 `Bright=yes` 的弹头仍走原有的伤害与闪光路径，键缺失或为 `no` 时同样如此。

## 地面阴影

`ExtraShadow=no` 让碎片不再绘制地面阴影（`0x00749CBE` 至 `0x00749CE8`）。默认的 `yes` 保持原版阴影，因此只有显式写入 `no` 才会改变绘制结果。碎片本体、调色板与混合方式都不受影响。

## 原版行为

Phobos 关闭时以上键都会被读取但不生效：碎片仍走原版的循环选择器，尾迹仍是隔帧生成，落水仍使用 `[General] Wake` 与 `[CombatDamage] SplashList`，到期弹头仍只有范围伤害与闪光，阴影照常绘制。

## 原版位置

- 碎片逻辑：`TechnoClass::ReceiveDamage` `0x00702281`..`0x0070256C`，其中类型选择器在 `0x007022EA`..`0x007023DF`，之后是 SHP 分支。
- VoxelAnim AI：`0x00749F30`，飞行 `0x0074A7AB`..`0x0074A949`，尾迹 `0x0074A70E`，落水 `0x0074A7EF`..`0x0074A829`，水花 `0x0074A035`..`0x0074A099`，陆地到期 `0x0074A13E`..`0x0074A225`。
- VoxelAnim 绘制：`VoxelAnimClass::DrawIt @ 0x00749B70`，阴影 `0x00749CBE`..`0x00749CE8`，本体 `0x00749DA8`。