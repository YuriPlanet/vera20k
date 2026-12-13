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

[SOMETECHNO]                     ; TechnoType
LandingAnim=                     ; 直接指定降落动画，优先于上面三行
CrashSpin.Multiplier=1.0         ; 视觉旋转速度倍率，默认 1.0
```

## 降落动画

原版 `Fly` 的着陆回调只播放两个硬编码名字：`IsDropship=yes` 时取 `DROPLAND`，否则 `Aircraft` 类型且 `Carryall=yes` 时取 `CARYLAND`，其余情况不播放。现在按下面的顺序解析：

1. 类型自己的 `LandingAnim`；
2. `IsDropship=yes` 取 `[AudioVisual] DefaultLandingAnim.Dropship`；
3. `Aircraft` 且 `Carryall=yes` 取 `[AudioVisual] DefaultLandingAnim.Carryall`；
4. 其余取 `[AudioVisual] DefaultLandingAnim`，未设置则不播放。

Phobos 关闭时，第 1 步和第 2–4 步的自定义值都不参与，仍按原版 `DROPLAND`/`CARYLAND`/不播放处理。INI 存储不保留空值，因此写 `LandingAnim=` 等于没有写这个键，会落到下一级默认。

## 坠毁旋转倍率

`CrashSpin.Multiplier` 只缩放 `FootClass::Crash` 写入的两个视觉角速度，不改变坠落轨迹、坠毁判定或三次 Scenario 随机抽取。大于 `1.0` 旋转更快，小于 `1.0` 更慢，`0` 停止旋转；负值按 `0`、超过 `4` 按 `4` 处理，避免异常配置把仿真值推出范围。原版 Ares `CrashSpin=no` 仍然优先：它关闭旋转时不会产生这两个速度，倍率也就没有作用。倍率只对当前 `Locomotor` 为 `Fly` 的对象生效，`Crashable=` 载具和其他坠毁方式保持原版。

## VERA20K 的归属

- `rules/object_type.rs`、`rules/object_type/reader.rs` — 按类型的 `LandingAnim` 和 `CrashSpin.Multiplier`。
- `rules/ruleset/general.rs` — `[AudioVisual]` 的三个默认降落动画键。
- `rules/ruleset/country_side.rs` — `landing_anim_for` / `crash_spin_multiplier_for`；Phobos 关闭时回到原版。
- `sim/world/fly_landing.rs` — 着陆回调使用解析后的动画名。
- `sim/world/crash.rs` — 在三次随机抽取之后、写入 `RockingState` 之前应用倍率。

## 残留

- 动画名仍须在 `[Animations]`/ART 中有效；名字不存在时只记调试日志，不会阻止着陆。
- 倍率影响的是视觉角速度，不改变 `Crash` 的随机流，因此不会改变联机同步或回放。
- 这两项不新增独立的配置哈希标记；联机仍按整份规则文件取一致，单独一个键会为该局打开 Phobos。
