---
layout: default
title: "可选的 Phobos 炮塔与炮管后坐"
lang: zh-CN
---

# 可选的 Phobos 炮塔与炮管后坐

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

原版尤里的复仇本身就有 Phobos 文档里那套后坐配置与状态；VERA20K 在所有构建中都会读取这些键。Phobos 游戏还会读取一个额外武器键 `TurretRecoil.Suppress=`，并把地面单位的原生武装替换为 `UnitExt::RecordRecoilData`；VERA20K 读取该键并复刻这条单位武装路径。

```ini
[VEHICLETYPE]                  ; 任意 TechnoType 段
TurretRecoil=                  ; 布尔，默认 false
TurretTravel=                  ; 整数像素，默认 2
TurretCompressFrames=          ; 游戏帧，默认 1
TurretHoldFrames=              ; 游戏帧，默认 1
TurretRecoverFrames=           ; 游戏帧，默认 1
BarrelTravel=                  ; 整数像素，默认取炮塔值
BarrelCompressFrames=          ; 游戏帧，默认取炮塔值
BarrelHoldFrames=              ; 游戏帧，默认取炮塔值
BarrelRecoverFrames=           ; 游戏帧，默认取炮塔值

[WEAPON]                       ; 仅 Phobos
TurretRecoil.Suppress=         ; 布尔，默认 false
```

读取器先把整份炮塔配置复制给炮管，再以这份副本为默认读四个炮管键；因此后续某层 rules 有该段却省略了某个炮管键时，该部件会重置为当前炮塔值。段不存在时读取器根本不会进入。各帧数下限钳到 1，行程保留符号。四个 `Barrel*` 键未写时继承；武器开关只在 Phobos 游戏中生效。

## 原生位置

`TechnoTypeClass::Constructor`（`0x711412..0x711454`）以 `TurretRecoil=false` 和两个部件的 `[行程=2, 压缩=1, 恢复=1, 保持=1]` 起步；保留读取器 `0x715269..0x7153DA` 按上面的顺序读这些键。`TechnoClass` 构造（`0x6F2F61..0x6F2FA9`）与 `InitManagers`（`0x6F4277..0x6F42E3`）把四个整数复制进每个运行时部件，位移从零开始。

成功的 `FireAt` 收尾（`0x6FF0B7..0x6FF15B`）要求虚拟 `HasTurret` 与类型的 `TurretRecoil`，然后分别武装炮塔和炮管（独立函数体 `0x70ECE0` 同样如此；`Mission_Missile` 会调用它）。行程为零的部件不变；否则进入压缩，倒计时 `max(compress, 1)`、速度 `travel / countdown`；已有位移**不会**清零，所以压缩、保持或恢复期间再次开火会从当前位置继续。`Techno AI`（`0x6FA4D1..0x6FA4FB`）按炮塔、炮管顺序用 `0x70ED10` 推进：每次活动访问先加位移、减倒计时，再处理边界；压缩交给保持（速度归零），一帧的保持直接继续，保持交给恢复（速度 `-travel / max(recover, 1)`），恢复清状态并把行程精确置零。这些是访问倒计时，不是 Scenario 时钟计时器。

原版 `GTGCAN` 与 `CAEAST02` 都读 `TurretRecoil=yes`、炮塔行程 0、炮管 `[8, 3, 3, 40]`：`0x6FA4D1` 在第 3 次访问结束压缩、第 6 次结束保持、第 46 次结束恢复。原版 `FPCW=0x0E7F` 会截断每次存储的 float，所以原版 `8/3` 得到速度 `0x402AAAAA`、峰值 `0x40FFFFFF`，略低于 8。

Phobos 的 `TechnoClass_FireAt_TurretRecoil` 钩子（`0x6FF0DD`，`src/Ext/Techno/Hooks.Firing.cpp:820-833`）每次开火都返回到 `0x6FF15B`，因此 Phobos 游戏中原生武装根本不会执行。武器未抑制时，钩子对 `UnitClass` 调用 `UnitExt::RecordRecoilData`（`src/Ext/Unit/Body.cpp:423-460`）：它先把两个部件的 `TravelSoFar` 归零，再武装；只有 `UnitClass` 会记录，建筑与步兵不会进入武装。VERA20K 对 `EntityCategory::Unit` 复刻“归零再武装”。非单位保留原生武装，因为该扩展只文档化 `VehicleType`，而钩子的非单位跳过会删掉原版建筑后坐；这是对 Phobos 的刻意偏差。EMP 炮的直接武装（`building_missile.rs`，`0x0044D48C..0x0044D4BB`）不是钩子覆盖的 FireAt 收尾；VERA20K 在该路径同样应用 `TurretRecoil.Suppress`，符合该键的“按武器”语义。

## VERA20K 的归属

- `rules/recoil.rs` — `RecoilConfig`，带炮塔→炮管复制的保留读取器、钳位和四参数顺序。
- `rules/weapon_type.rs` — `phobos_turret_recoil_suppress`，用 Phobos 读取器读入，使武器键能打开开关；`turret_recoil_suppressed` 还会问 Phobos 是否在玩。
- `sim/entity_store/voxel_recoil.rs`、`sim/game_entity/voxel_recoil_state.rs` — 两个部件、原生 `fire`、Phobos 的“归零再武装”、访问状态转换和只读绘制输出。
- `sim/world/world_spawn/construction.rs` — 生成时 `InitManagers` 的复制。
- `sim/combat/world_fire.rs` — 成功发射后的武装、单位的归零再武装，以及被抑制武器的门控。
- `sim/world/techno_ai/building_missile.rs` — EMP 炮的直接武装，以及同一抑制门控。
- `sim/world/techno_ai/common_body.rs` — `Techno AI` 在 `ChargeTurret` 之前的推进。
- `app/presentation/instances/shp.rs` 与 `model_art.rs` — 炮塔与炮管的平移，以及任一部件运动时的体素缓存绕过。

后坐只改变绘制：不抽 RNG、不写时钟计时器、不做 detach，也不进入模拟哈希，和相邻的炮塔动画帧一样。它会被存档以保持视觉连续。

## 兼容说明

- Rust 用 `f32`（就近舍入）保存速度与行程，原版经 x87 截断；在六十次原版访问里两者的状态与倒计时完全一致，固定历史中的位移最多相差 0.00002 个模型单位。两者最后都精确归零。
- Phobos 页面把它的实现称为模拟而非逆向结果；VERA20K 按上面列出的原版指令实现。
- Phobos 钩子还会跳过非单位的原生 FireAt 武装。VERA20K 在非单位保留原生武装，因为该扩展只文档化 `VehicleType`，且不能让开关删掉原版建筑后坐；这是对 Phobos 的刻意偏差，不是对 gamemd 的偏差。
- EMP 炮的直接武装不在 FireAt 钩子覆盖范围内，所以 Phobos 不会抑制它。VERA20K 在该路径同样应用武器键，以符合文档中的“按武器”语义，而不是钩子的实际覆盖范围。
- `TurretRecoil.Suppress` 只影响表现，不改变这一发、伤害、装填、RNG 或模拟哈希。
