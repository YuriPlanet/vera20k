---
layout: default
title: "火焰粒子目标与气体漂浮"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 火焰粒子目标与气体漂浮

两个 Phobos 粒子键：一个决定火焰粒子系统是否跟随创建者转身调整目标，另一个决定气体粒子每帧能漂移多远。

```ini
[ParticleSystemType]
AdjustTargetCoordsOnRotation=yes  ; 布尔值，默认 yes

[ParticleType]
Gas.MaxDriftSpeed=2               ; 整数，默认 2（TS 默认为 5）
```

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `[ParticleSystemType] AdjustTargetCoordsOnRotation` | `yes` | 设为 `no` 时，创建者转身期间火焰系统保持原位置和原目标 |
| `[ParticleType] Gas.MaxDriftSpeed` | `2` | 气体水平漂浮值的绝对上限 |

`Gas.MaxDriftSpeed=` 属于粒子系统 `HoldsWhat=` 指向的**粒子类型**
（`[ParticleType]`），不属于粒子系统。Phobos 从 `ParticleTypeExt` 读取它，
写在 `[ParticleSystemType]` 段中不会生效。

## 原生路径

`ParticleSystemClass::AI_Fire @ 0x0062F9A0` 先检查创建者身体是否在转身，
只有转身时才进入 `0x0062FA41`。该段沿创建者朝向重新计算目标点，写入系统
`+0xD4`，再以创建者的 FLH 调用 `SetLocation`；它同时设置「目标已摆动」字节，
让生成节奏在每三帧时也能生成。键为 `no` 时，Phobos 的
`ParticleSystemClass_FireAI_TargetCoords` 钩子从 `0x0062FA41` 跳到
`0x0062FBAF`，整段都不执行：系统保持原位置、原目标和普通 `SpawnFrames=`
节奏。

`ParticleClass::Gas_AI @ 0x0062BD50` 仅在 `Random() % 8 == 0` 时抽取漂浮，
给某一轴加 `-1..=1`，然后同时钳制两轴。原版边界是
`0x0062BE0C` 的 `-2` 和 `0x0062BE2B` 的 `2`。Phobos 的
`ParticleClass_Gas_AI_DriftSpeed` 钩子位于 `0x0062BE30`，把边界换成
`-Gas.MaxDriftSpeed` 和 `Gas.MaxDriftSpeed`。它先比较 `> max`、再比较
`< -max`；原版先比较下界，两者只在参数为负时不同。

## VERA20K 的实现位置

- `rules/particle_system_type.rs`：`adjust_target_coords_on_rotation`。
- `rules/particle_type.rs`：`gas_max_drift_speed`。
- `rules/ruleset/lookup.rs`：受 Phobos 开关控制的两个解析器
  （`particle_system_adjust_target_coords_on_rotation`、
  `particle_gas_max_drift_speed`）；Phobos 关闭时返回原版的 `yes`/`2`。
- `sim/particles/fire.rs`：`tick_system_with` 仅在解析器返回 `yes` 时执行摆动段。
- `sim/particles/gas.rs`：`roll_drift` 使用解析后的上限，并按原版顺序比较，
  不使用 `i32::clamp`。
- `rules/ruleset/config_hash.rs`：`phobos-particle-settings-v1` 分块，仅在作者
  写入非默认值时加入摘要。

## 残余差异

- `Gas.MaxDriftSpeed=` 为负数时，Phobos 仍按「先 `> max`，再 `< -max`」的
  顺序比较，实际范围会反转。VERA 照此实现，而不是像参数校验那样拒绝该值。