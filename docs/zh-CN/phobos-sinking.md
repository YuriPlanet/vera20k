---
layout: default
title: "可选的 Phobos 沉船规则"
lang: zh-CN
---

# 可选的 Phobos 沉船规则

这组键替代“死亡的水面载具是否沉没”的硬编码判定，以及每帧固定 5 lepton 的下沉步长。它们属于 Phobos 兼容集：代码在每个构建中，并由游戏数据开启（[Phobos 开关](phobos.md#the-phobos-switch)），任一键都会为该局开启 Phobos；未写 `Sinkable=` 时，Phobos 关闭按原版判定，Phobos 开启则钩子缺省使用同样的类型检查，但重量比较为严格 `>`。

```ini
[General]
Sinkable=                 ; 布尔，未设置则按 Phobos 缺省或原版类型判定
SinkSpeed=5               ; 整数，每帧 lepton
Sinkable.SquidGrab=yes    ; 布尔

[SOMEVEHICLE]             ; VehicleType
Sinkable=                 ; 布尔，默认取 [General] Sinkable
SinkSpeed=                ; 整数，默认取 [General] SinkSpeed
Sinkable.SquidGrab=       ; 布尔，默认取 [General] Sinkable.SquidGrab
```

## Sinkable

原版判定在 `0x00737DE2`：Unit 只有在 `Naval=yes`、不是 `Underwater=` 或 `Organic=`、`Weight >= [General] ShipSinkingWeight`、位于 Water 格且当前不在超时空进入状态时才会沉没。Phobos 用 `UnitTypeExt::Sinkable` 替换前四项类型检查；Water 格与 warping 检查仍保留在 `GoOtherChecks`。Phobos 的缺省回退使用严格 `Weight >`，因此刚好等于 `ShipSinkingWeight` 的舰体会在 Phobos 开启且未写沉船键时爆炸；Phobos 关闭时原版判定仍为 `>=`。

因此 `Sinkable=yes` 可让非 Naval 或重量不足的载具在水面进入沉没生命周期，`Sinkable=no` 则让原本吃水足够的舰船也走 `Death_Explosion`。按类型的值优先于 `[General] Sinkable=`；两者都未设置时，Phobos 开启按严格 `>`，Phobos 关闭按原版 `>=`。和 Phobos 的 `UnitTypeExt` 一样，该键只从 `VehicleTypes` 读取。

## SinkSpeed

`SinkSpeed=` 是舰体每帧下沉的 lepton 数。Phobos 的 `UnitClass_Update_SinkSpeed` 钩子在 `0x007364DC` 用类型值替换原版固定 5 lepton 的减法；按类型的键优先于 `[General] SinkSpeed=`，全局默认是 5。飞行器保留原版每帧 5 lepton 的 Aircraft 下沉步长，因为该键属于 `UnitTypeExt`。负值或不受限的整数不会被截断，这与 Phobos 的 `Valueable<int>` 读取一致。

## Sinkable.SquidGrab

巨型乌贼的 cull 位于 `0x00629C67`：原版路径设置 `IsSinking=1`、调用 `Destroyed(owner)` 并眩晕受害者。`Sinkable.SquidGrab=no` 改为造成 `Strength` 点 `C4Warhead=` 致命伤害，攻击者是乌贼、伤害所属方是乌贼的所属方。随后普通死亡接收器决定是否沉没：`Sinkable=no` 会爆炸，而 `Sinkable=yes` 在水面仍会进入沉没生命周期。按类型的值默认取 `[General] Sinkable.SquidGrab=`，其默认是 `yes`。受害者不是 Unit 时仍走原版 cull 分支。

## VERA20K 的归属

- `rules/object_type.rs` — 三个可空的 `VehicleType` 字段。
- `rules/object_type/reader.rs` — 只为 `VehicleTypes` 读取它们。
- `rules/ruleset/general.rs` — 三个 `[General]` 值及其默认值。
- `rules/ruleset/config_hash.rs` — 加入非默认沉船配置的指纹，避免联机房混用不同取值。
- `sim/combat/destruction_effects.rs` — `unit_sinks_on_death`，按类型、再全局、最后按 Phobos/原版门限回退，之后仍检查 Water 格与 warping。
- `sim/world/sinking.rs` — Unit 每帧 `SinkSpeed` 步长。
- `sim/combat/parasite_grapple.rs` — SquidGrab 致命伤害分支及其 `C4Warhead` 接收器调用。

来源：`src/Ext/Unit/Hooks.cpp` 中 `0x00737DE2`、`0x007364DC` 和 `0x00629C67` 的钩子；`src/Ext/UnitType/Body.h` 的 `UnitTypeExt::Sinkable`、`SinkSpeed` 与 `Sinkable_SquidGrab`；以及 `src/Ext/Rules/Body.cpp` 中的 `[General]` 字段。

## 兼容说明

- `Sinkable=yes` 不会让单位在非 Water 格或 warping 进入时沉没；这两项原版检查位于覆盖之后。
- `SinkSpeed` 不做截断。负值会让舰体上升而不是下沉，这与 Phobos 原始 `Valueable<int>` 的行为一致。
- 乌贼 cull 分支的伤害严格使用受害者类型的 `Strength=` 与 `C4Warhead=`；它不另加伤害来源，也不写第二条击杀记录。
