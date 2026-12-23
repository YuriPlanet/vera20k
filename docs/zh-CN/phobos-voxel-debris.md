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
DebrisTypes.Limit=                ; 布尔值，两个配对列表多于一项时默认为 yes
DebrisMinimums=                   ; 整数列表，与 DebrisMaximums 一一对应

[VoxelAnimType]                   ; [VoxelAnims] 中的一项
Trailer.SpawnDelay=               ; 游戏帧，默认 2
ExplodeOnWater=                   ; 布尔值，默认 no
Warhead.Detonate=                 ; 布尔值，默认 no
WakeAnim=                         ; 动画列表，默认取 [General] Wake
SplashAnims=                      ; 动画列表，默认取 [CombatDamage] SplashList
SplashAnims.PickRandom=           ; 布尔值，默认 no
ExtraShadow=                      ; 布尔值，只读取、不生效，见下
```

## 碎片数量限制

Phobos 开关打开时，整段带类型的碎片逻辑都换成 Phobos 对 `0x702299` 的替换实现，不再走原版选择器——无论类型有没有写这些键。碎片总数在 `MinDebris..=MaxDebris` 内抽取（原版上界少一帧，是 `MaxDebris - 1`）。

`DebrisMinimums` 与 `DebrisMaximums` 一样按位置与 `DebrisTypes=` 一一对应：第 *n* 项是第 *n* 种碎片的下限。索引超出列表时重复最后一项，列表为空则为 0；下限不会夹到上限，所以 `DebrisMinimums=3` 配 `DebrisMaximums=1` 会取到 1..3。每一项在 `RandomRanged(下限, max(1, DebrisMaximums[n]))` 内取值，因此上限写 0 时仍可取 0..1。若某项会超出剩余总数，只补足剩余部分。

`DebrisTypes.Limit` 是 Phobos 的 `Nullable<bool>`：键缺失时取 `min(DebrisTypes.Count, DebrisMaximums.Count) > 1`。`yes` 表示对列表只做**一次**遍历就结束；`no` 表示遍历完回到开头，直到总数用尽，也就是原版的循环。

Phobos 的金属碎片分支只在 `[General] MetallicDebris=` 至少有一项时才执行，空列表既不生成碎片也不消耗随机数；原版则照常按 budget 抽取随机数，索引越界后再被丢弃。运输载具里的乘员死亡时，Phobos 也整段跳过（`pThis->Transporter`）：不出碎片、不抽数。

为防止过大的配置值或连续抽到零导致卡顿，VERA20k 将每次死亡的 Phobos 碎片数和抽取次数分别限制在 4096 以内。

## 尾迹生成间隔

`Trailer.SpawnDelay` 是两次生成 `TrailerAnim=` 之间相隔的游戏帧。Phobos 为每片碎片维护一个初始即到期的计时器，所以第一次飞行就会生成一次尾迹，之后每隔 `Trailer.SpawnDelay` 帧再生成。默认值 2 就是原版隔帧的节奏；1 表示每帧都生成，非正值按 1 处理。尾迹动画按 `GameCreate<AnimClass>(..., 1, 1)` 以 delay 1 生成，并带上碎片的所属方。

VERA20k 根据存档中的剩余寿命计算尾迹间隔。流星的初始寿命会随机缩短，因此第一段尾迹的出现时间可能有偏差。

`TrailerAnim` 本身是原有键：原版没有任何 `[VoxelAnims]` 段写入它，所以原版不会生成尾迹。

## 落水行为

碎片落在低于甲板的水面时会先播放尾迹、再播放水花，两者都用碎片自己的坐标，不做高度偏移。如果两者都随机选取，则先抽取水花，再抽取尾迹，播放顺序仍是尾迹在前。

- `WakeAnim=` 给出尾迹候选列表：随机取一项（`RandomRanged(0, len - 1)`，只有一项时不消耗随机数），流星同样生效。没有 `[AnimTypes]` 条目的名字在读表时就丢弃，抽取只在能解析的项之间进行；列表为空时沿用原版规则：非流星取 `[General] Wake=`，流星不播放。
- `SplashAnims=` 替代 `[CombatDamage] SplashList=` 作为水花来源：设为 `none` 可禁用水花。省略该键或留空时沿用全局列表，设为 `<default>` 可恢复全局列表。选择规则是水面取第一项、流星取最后一项，同样只在能解析的项之间计数。`SplashAnims.PickRandom=yes` 时在生效列表内随机。
- `ExplodeOnWater=yes` 完全跳过尾迹与水花，改为执行陆地上的到期流程：先是弹头，再是 `ExpireAnim=`，坐标不变。

尾迹、水花与 `ExpireAnim=` 继承碎片的所属方。这些效果暂不支持 `CreateUnit.Owner`、`MakeInfantryOwner` 和自定义阵营配色。回退到 SHP 碎片时仍沿用原版高度偏移，且不设置所属方。

`none` 与 `<none>` 这类标记会被丢弃，所以写成 `WakeAnim=none` 的列表为空，仍走原版回退；键缺失时列表同样为空。

## 到期弹头

陆地到期先结算弹头，再播放 `ExpireAnim=`，普通范围伤害记在碎片所属方名下，并遵循弹头的 `Tiberium=` 设置。`Warhead.Detonate=yes` 让弹头完整释放——`AnimList=`、闪光与伤害各执行一次——而不是只做范围伤害加闪光。它不要求 `Bright=yes`；`Bright` 只决定引爆是否产生闪光。键缺失或为 `no` 时仍走伤害加闪光，落水流程则两者都不执行。

## 地面阴影

`[VoxelAnimType]` 上的 `ExtraShadow=` 只读取、不生效，Phobos 也是如此：它唯一的消费者是 `AnimTypeExt` 的 `AnimClass::DrawIt @ 0x423365`，所以 Voxel 碎片始终使用模型自带的阴影。

## 原版行为

Phobos 关闭时以上键都会被读取但不生效：碎片仍走原版的循环选择器与 `MaxDebris - 1` 上界，尾迹仍是隔帧生成，落水仍使用 `[General] Wake` 与 `[CombatDamage] SplashList` 及其首/末项选择，到期弹头仍只有范围伤害与闪光，阴影照常绘制。

## 原版位置

- 碎片逻辑：`TechnoClass::ReceiveDamage` `0x00702281`..`0x0070256C`，其中类型选择器在 `0x007022EA`..`0x007023DF`，之后是 SHP 分支。Phobos 用 `0x702299`..`0x702572` 整段替换（`src/Misc/Hooks.BugFixes.cpp`）。
- VoxelAnim AI：`0x00749F30`，飞行 `0x0074A7AB`..`0x0074A949`，尾迹 `0x0074A70E`，落水 `0x0074A7EF`..`0x0074A829`，水花 `0x0074A035`..`0x0074A099`，陆地到期 `0x0074A13E`..`0x0074A225`。Phobos 的到期钩子在 `0x74A027`（`src/Ext/VoxelAnim/Hooks.cpp`），落水共用逻辑在 `AnimExt::HandleDebrisImpact`（`src/Ext/Anim/Body.cpp`）。
- VoxelAnim 绘制：`VoxelAnimClass::DrawIt @ 0x00749B70`，阴影 `0x00749CBE`..`0x00749CE8`，本体 `0x00749DA8`。