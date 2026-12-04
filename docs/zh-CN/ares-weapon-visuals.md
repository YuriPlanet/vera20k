---
layout: default
title: "可选的 Ares 武器视觉效果"
lang: zh-CN
---

# 可选的 Ares 武器视觉效果

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都允许武器为辐射束、电弧与声波/磁控/激光波着色，按选定的目标类别反转波形，发射泰伯利亚之日的激光波，并发射分离式轨道炮。

```ini
[MyRadBeam]                      ; rulesmd.ini 的 WeaponType 节
IsRadBeam=yes
Beam.Color=255,0,128             ; 否则用 ChronoBeamColor（超时空）或 RadColor
Beam.Duration=15                 ; 帧
Beam.Amplitude=40.0
Beam.IsHouseColor=no             ; yes 时保持开火阵营的颜色

[MyBolt]
IsElectricBolt=yes
Bolt.Color1=255,255,255          ; 第一外圈、第二外圈、中心股
Bolt.Color2=0,0,255
Bolt.Color3=128,128,255
Bolt.ParticleSystem=SparkSys     ; `none` 不生成；未设置时用 DefaultSparkSystem

[MySonic]
IsSonic=yes
Wave.Color=0,0,64                ; 三个整数，逐通道相加
Wave.Intensity=0,256,256         ; 三个整数，逐通道提亮
Wave.IsHouseColor=no             ; yes：用所有者的阵营颜色作 Wave.Color
Wave.ReverseAgainstVehicles=no   ; 默认取 IsMagBeam
Wave.ReverseAgainstAircraft=no
Wave.ReverseAgainstBuildings=no
Wave.ReverseAgainstInfantry=no
Wave.ReverseAgainstOthers=no

[MyLaserWave]                    ; 在 IsLaser/IsElectricBolt/IsRadBeam/IsRadEruption 之后
Wave.IsLaser=yes                 ; WaveClass 类型 1；与 IsMagBeam 同用时忽略
Wave.IsBigLaser=no               ; yes：类型 2，更窄的 BigLaser 拐角
AmbientDamage=10                 ; 光束存在的 22 帧里每帧对其所在格造成伤害

[MyRail]
IsDetachedRailgun=yes            ; 每次射击都生成轨道炮直线与系统
```

其他对局会忽略上面每个键，保留原版的绘制与波形规则。

## Ares 对局中的波形规则

每个声波与磁控波都经由 Ares 的 `CreateWave` 构建，因此下列规则对原版武器同样成立（对只有 Ares 才会创建的激光波也成立）：

- 构造函数先收发射源，再收目标。
- 目标留在射程内时，波会持续跟踪：磁控波向所有者的 InRange 查询发射它的那个槽位，其他波则用武器 `Range` 与所有者—目标三维距离除以根号 2 比较（原版规则是固定的 2172 lepton）。光束从该槽位的 FLH 引出。
- 带 `AmbientDamage` 的武器，对上一帧更新记录下的格子造成伤害，时机在波更新之前，适用于所有波形；伤害用的是发射时的武器，而不是所有者当前的主武器。没有该键的武器不造成伤害。
- 激光波（`TechnoClass_Fire_OtherWaves 10056E60`，钩子 `0x6FF5F5`）在每次射击时创建，替换发射者的波链接。其构造函数把两个端点各自推过对方 5%，并一次性记录光束下的格子；此后它不再更新。它每帧对这些格子造成伤害，随后强度从 160 每次减 6，低于 32 时消失（共 22 帧）。它按声波多边形绘制，按强度或武器的 `Wave.Color`/`Wave.Intensity`（默认 64,0,96 与 0,0,0，即原版混合）提亮红蓝通道，且始终按细节级别 2 绘制。

## VERA20K 的归属

- `rules/ares_weapon.rs`：这些键（WeaponTypeExt 构造函数 `100548B0`、`LoadFromINIFile 10055520`）；`Bolt.ParticleSystem` 由 `rules/native_processing.rs` 中的有序处理器解析。
- `sim/combat/radiation_beam.rs`：`SpawnRadBeam` 的 Ares 钩子（`10056010`/`10056080`，gamemd `0x6FD64A`/`0x6FD79C`）；表现层解析阵营颜色（+0x56F9）。
- `sim/combat/electric_bolt.rs`、`render/electric_bolt.rs`：`CreateBolt` 以及电弧颜色与粒子钩子（`10056350`、`100561F0`..`100562C0`）。
- `sim/combat/world_fire.rs`：分离式轨道炮（`1004D0C0`/`1004D0F0`）。
- `sim/world/mod.rs`、`sim/world/techno_ai.rs`、`sim/wave.rs`：`CreateWave`（`10055160`）、`WaveClass_Update`（`100571A0`）、`Update_Beam`（`10057290`）与 `DamageCell`（`10056FA0`）；所有者的波槽位是实体上的 TechnoExt+8。
- `sim/combat/world_fire.rs`：`TechnoClass_Fire_OtherWaves` 的激光分支（`10056E60`）；`sim/wave.rs` 持有激光类型的构造函数与 `Draw_NonMagnetic` 几何（`0x75E950`、`0x761640`）。
- `app/presentation/fire_effects.rs`、`render/wave_geometry.rs`、`render/terrain_surface_lines.wgsl`：`GetWaveColorData`（`10055270`）与 `ModifyWaveColor`（`10055920`）作为表面线模式 11，以及 89999 表钳制（`100570B0`）。激光：`Draw_Laser`（`0x7609E0`）作为 `WavePolygon::Laser`，连同 `WaveClass_Draw_Colors/Draw2/Draw3`（`10057080`/`10057000`/`10057040`）与 `Draw_NodLaser_Details`（`10057120`）。

## 未移植

本链没有未移植项。Ares 激光波走共享的连续 Z 光栅；`Draw_Laser` 的环形绕回 Z 分支（内缩 2）仅保留给测试，与 Sonic 和 MagBeam 相同。
