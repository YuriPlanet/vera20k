---
layout: default
title: "碾压倾斜与减速"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 可选：碾压倾斜与减速

每个 VERA20K 构建都带有这个扩展。当游戏按 Phobos 规则运行时
（`RuleSet::phobos()`）它才生效。它控制 Drive 载具在碾压其他载具或围墙时
如何前倾，以及 `MovementZone=CrusherAll` 载具在碾压时减速多少。Phobos
也钩住了 Ship 的基础速率；VERA 的 Ship 分支尚未接入，列在残留差异中。

```ini
[General]
CrushSlowdownMultiplier=0.2       ; 双精度浮点，默认 0.2
SkipCrushSlowdown=false           ; 布尔值，默认 false

[VEHICLETYPE]
TiltsWhenCrushes.Vehicles=        ; 布尔值，默认取 TiltsWhenCrushes=
TiltsWhenCrushes.Overlays=        ; 布尔值，默认取 TiltsWhenCrushes=
CrushForwardTiltPerFrame=         ; 浮点，默认 -0.050000001
                                  ; Ship 碾压覆盖物时默认 -0.02
CrushOverlayExtraForwardTilt=0.02 ; 浮点，默认 0.02
CrushSlowdownMultiplier=          ; 默认取 [General]
SkipCrushSlowdown=                ; 默认取 [General]
```

`TiltsWhenCrushes.Vehicles` 替换原版 `TiltsWhenCrushes=` 字节在
`0x4B1A4B` 载具倾斜写入处的判断，并控制 `0x741941` 的每单元格尾段。
设为 false 会同时跳过两者；设为 true 时即使当前速率非零也会直接写入设定值，
与 Phobos 钩子一致。`TiltsWhenCrushes.Overlays` 对 `0x4B19F7` / `0x6A108D`
的基础写入和 `0x73B05B` 的额外叠加做同样的控制。类型不写这些键时沿用
原版结果；Phobos 开关关闭时这些键都不会被读取。

`CrushForwardTiltPerFrame` 是开始碾压倾斜时写入的每帧前倾速率，替换
Drive 载具原版的 `-0.05`。Phobos 给 Ship 碾压覆盖物保留单独的 `-0.02`
默认值，但 VERA 尚未执行这个 Ship 基础分支（见残留差异）。
`CrushOverlayExtraForwardTilt` 会在覆盖物碾压之后叠加到 Drive 速率上，
默认取原版的 `0.02`。

`CrushSlowdownMultiplier` 限制 `CrusherAll` 载具越过载具或围墙后的履带
速度。类型值优先，其次 `[General]`，最后是原版 `0.2`。`SkipCrushSlowdown`
在碾压减速标志置位时跳过这个上限；它和把倍率设为 `1.0` 不同。类型值优先，
其次 `[General]`，最后为 false。

Phobos 开关关闭时，基础倾斜速率仍由原版 `TiltsWhenCrushes=` 字节控制，
每单元格的覆盖物额外倾斜也仍会无条件叠加，和原版完全一致。

## 原生位置

Phobos 的 `UnitClass_PerCellProcess_TiltWhenCrushes` 位于 `0x73B05B`
（长度 6，返回 `0x73B074`，`src/Ext/Unit/Hooks.Crushing.cpp`），替换原版
无条件执行的 `fadd 0.02`。`TiltsWhenCrushes.Overlays` 为 false 时跳过这次
叠加；否则叠加 `CrushOverlayExtraForwardTilt`。

`UnitClass_OverrunSquare_TiltWhenCrushes` 位于 `0x741941`（长度 6，返回
`0x74195E`），替换原版的零速率判断：键启用时无条件写入
`CrushForwardTiltPerFrame`，键关闭时跳过尾段。
`DriveLocomotionClass_WhileMoving_CrushTilt` 钩住 `0x4B19F7` 和 `0x4B1A4B`
（长度 `0xD`，分别返回 `0x4B1A04` 和 `0x4B1A58`），
`ShipLocomotionClass_WhileMoving_CrushTilt` 钩住 `0x6A108D`（长度 `0xD`，
返回 `0x6A109A`）；它们替换原版 `-0.050000001` / Ship `-0.02` 的写入。
VERA 目前只接入 Drive 分支；Ship 写入是残留差异。钩子替换原版写入，
但只控制尾段和额外叠加；VERA 在 Drive 基础写入上补充对应的
`.Vehicles` / `.Overlays` 判断，因此 false 才符合“不倾斜”的文档语义
（见残差）。

`DriveLocomotionClass_WhileMoving_CrushSlowdown` 位于 `0x4B1150`
（长度 9，返回 `0x4B116B`），`ShipLocomotionClass_WhileMoving_CrushSlowdown`
位于 `0x6A0813`（长度 `0xB`，返回 `0x6A082E`）；它们把原版对 `0.2` 的
`min` 替换为 `CrushSlowdownMultiplier`。`SkipCrushSlowdown` 钩住
`0x4B1146` 和 `0x6A0809`（长度 6），各自返回 `origin + 0x3C`
（`0x4B1182` 和 `0x6A0845`），从而跳过上限写入，同时保留 Foot 标志。

## VERA20K 的实现位置

- `rules/ruleset/general.rs` — 两个 `[General]` 值。
- `rules/object_type.rs`、`rules/object_type/reader.rs` — 每载具类型的可空值。
- `rules/object_type/queries.rs` — 生效值及原版回退。
- `rules/ruleset/config_hash.rs` — 全局值和每类型值进入多人规则摘要。
- `sim/rocking/rocking_state.rs`, `sim/entity_store/rocking.rs` — 原版速率写入和额外叠加。
- `sim/movement/per_cell.rs` — 每单元格的载具/覆盖物倾斜，以及原版无条件叠加。
- `sim/movement/track_host.rs` — 基础倾斜写入和速率选择。
- `sim/movement/drive_locomotion.rs`、`sim/movement/track_speed.rs` — 自定义减速上限和跳过分支。

## 残留差异

- VERA20K 会拒绝非有限或不在 `0.0..=1.0` 范围内的
  `CrushSlowdownMultiplier`，回退到 `0.2`。Phobos 直接读取原始 double，
  因此大于 `1.0` 或小于 `0.0` 的值在那里会表现不同；这个限制用于防止
  坏地图数据把速度反转。
- Ship 基础分支 `0x6A108D` 尚未接入：`track_host` 的基础倾斜写入只在
  已付费的 Drive 放置点执行。Ship 的每单元格尾段和覆盖物额外叠加仍读取这些
  键，只有 Ship 基础 `-0.02` 写入缺失；目前夹具里也没有 Ship 钩子的执行基准。
- Phobos 自身的钩子并不控制 `0x4B19F7` / `0x4B1A4B` / `0x6A108D` 的基础写入；
  它只控制 `0x73B05B` 的额外叠加并替换 `0x741941` 尾段。VERA 把 `.Overlays`
  和 `.Vehicles` 也应用到这些基础写入，因此 false 才符合文档里的“不倾斜”。
  只有键与原版 `TiltsWhenCrushes=` 字节矛盾时，才和原版 Phobos 不同。
- 这些键只对 VehicleType 读取。Mech 和步兵的碾压路径仍使用各自的原版
  倾斜写入。
- Phobos 关闭时，`0x741941` 每单元格尾段仍按原版只从 0/NaN 写入 `-0.05`，
  不受 `TiltsWhenCrushes=` 影响。
- `SkipCrushSlowdown` 只在 Foot+6B5 置位时查询。其他刹车和加速分支仍执行
  原版算术。
