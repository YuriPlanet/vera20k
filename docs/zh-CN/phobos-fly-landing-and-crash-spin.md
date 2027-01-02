---
layout: default
title: "可选的 Phobos 降落动画与坠毁旋转倍率"
lang: zh-CN
---

# 可选的 Phobos 降落动画与坠毁旋转倍率

这两项 Phobos 行为都只作用于 `Locomotor=Fly` 的科技对象。和 `FlyNoWobbles` 一样，它们在所有构建中都可用，由下列键开启；`[General] Phobos=` 与玩家设置仍是总开关，关闭时回到原版行为。

```ini
[AudioVisual]
DefaultLandingAnim=              ; 通用降落动画，默认不播放
DefaultLandingAnim.Dropship=     ; IsDropship=yes 的降落动画，默认 DROPLAND
DefaultLandingAnim.Carryall=     ; Carryall=yes 的降落动画，默认 CARYLAND

[AIRCRAFT]                       ; AircraftType
LandingAnim=                     ; 直接指定降落动画，优先于上面三行
CrashSpin.Multiplier=1.0         ; 视觉旋转速度倍率，默认 1.0
```

## 降落动画

原版 `Fly` 的着陆回调只播放两个硬编码名字：`IsDropship=yes` 时取 `DROPLAND`，否则 `Aircraft` 类型且 `Carryall=yes` 时取 `CARYLAND`，其余情况不播放。现在按下面的顺序解析：

1. `AircraftType` 自己的 `LandingAnim`；
2. `IsDropship=yes` 取 `[AudioVisual] DefaultLandingAnim.Dropship`；
3. `Aircraft` 且 `Carryall=yes` 取 `[AudioVisual] DefaultLandingAnim.Carryall`；
4. 其余取 `[AudioVisual] DefaultLandingAnim`，未设置则不播放。

动画名必须在 `[Animations]`/ART 中存在；名字无效时按未设置处理，继续落到 `DROPLAND`/`CARYLAND`，不会截断回退链。`<default>` 和 `none`/`<none>` 会清空对应键；空值保持原 API 的未设置状态。Phobos 关闭时，类型键和三个自定义全局值都不参与，仍按原版 `DROPLAND`/`CARYLAND`/不播放处理。

## 坠毁旋转倍率

`CrashSpin.Multiplier` 只缩放 `FootClass::Crash` 写入的两个视觉角速度。Phobos 的钩子 `0x4DECBB` 在倍率为正时，把倍率乘进 double 乘积，再做 f32 存储截断；因此本实现也在 `spin_rate` 内部、存储截断之前应用。大于 `1.0` 旋转更快，小于 `1.0` 更慢，没有额外上限。

倍率 `<= 0` 时，Phobos 用 `SkipGameCode` 替换整个旋转块：三次 Scenario 随机抽取和 `RockingState` 都不会发生。本实现按此处理，所以零值或负值不只是“停转”，还会改变后续随机流；这与 Phobos 一致，无法同时做到“只改视觉且不动随机流”。

Ares `CrashSpin=no` 仍然优先：它关闭旋转时不会产生这两个速度，倍率也就没有作用。倍率只对当前 `Locomotor` 为 `Fly` 的对象生效；`Crashable=` 载具和其他坠毁方式保持原版。

## VERA20K 的归属

- `rules/object_type.rs`、`rules/object_type/reader.rs` — 按 `AircraftType` 的 `LandingAnim` 和非建筑 `TechnoType` 的 `CrashSpin.Multiplier`。
- `rules/ruleset/general.rs` — `[AudioVisual]` 的三个默认降落动画键。
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`；Phobos 关闭时回到原版，并按动画目录校验名字。
- `sim/world/fly_landing.rs` — 着陆回调使用解析后的动画名。
- `sim/world/crash.rs` — 在 double 阶段应用倍率；`<=0` 跳过整个旋转块和三次随机抽取。

## 兼容说明

- 无效动画名现在按 Phobos 的 `AnimTypeClass::Find` 语义回退；不再只记调试日志。
- 正倍率不改变 `Crash` 的随机流；`<=0` 按 Phobos 跳过三次抽取，会改变之后的随机流和状态哈希。同一份规则的回放仍一致，不同 Phobos 设置由规则/开关区分。
- 这两项不新增独立的配置哈希标记；联机仍按整份规则文件取一致，单独一个键会为该局打开 Phobos。
