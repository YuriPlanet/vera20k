---
layout: default
title: "可选的Ares武器视觉效果"
lang: zh-CN
---

# 可选的Ares武器视觉效果 <a id="optional-ares-weapon-visuals"></a>

[English](../ares-weapon-visuals.md) · **简体中文** · [Deutsch](../de/ares-weapon-visuals.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个版本都会让武器为其辐射束、电动螺栓和声波/磁控管/激光波着色，针对选定的目标类别反转波，发射泰伯利亚之日激光波并发射分离式轨道炮。

```ini
[MyRadBeam]                      ; rulesmd.ini WeaponType section
IsRadBeam=yes
Beam.Color=255,0,128             ; else ChronoBeamColor (temporal) or RadColor
Beam.Duration=15                 ; frames
Beam.Amplitude=40.0
Beam.IsHouseColor=no             ; yes keeps the firing House's colour

[MyBolt]
IsElectricBolt=yes
Bolt.Color1=255,255,255          ; first outer, second outer, centre strand
Bolt.Color2=0,0,255
Bolt.Color3=128,128,255
Bolt.ParticleSystem=SparkSys     ; `none` spawns none; unset: DefaultSparkSystem

[MySonic]
IsSonic=yes
Wave.Color=0,0,64                ; three ints, added per channel
Wave.Intensity=0,256,256         ; three ints, per-channel brightening
Wave.IsHouseColor=no             ; yes: the owner's House colour as Wave.Color
Wave.ReverseAgainstVehicles=no   ; default IsMagBeam
Wave.ReverseAgainstAircraft=no
Wave.ReverseAgainstBuildings=no
Wave.ReverseAgainstInfantry=no
Wave.ReverseAgainstOthers=no

[MyLaserWave]                    ; past IsLaser/IsElectricBolt/IsRadBeam/IsRadEruption
Wave.IsLaser=yes                 ; WaveClass type 1; ignored with IsMagBeam
Wave.IsBigLaser=no               ; yes: type 2, the narrower BigLaser corners
AmbientDamage=10                 ; struck on the beam's cells each of its 22 frames

[MyRail]
IsDetachedRailgun=yes            ; railgun line and system on every shot
```

其他游戏会忽略上面的每个键并保留股票绘制和波动规则。

## Ares游戏中的波浪规则 <a id="wave-rules-in-ares-games"></a>

每个声波和磁控管波都是通过 Ares 的`CreateWave` 构建的，因此这些也适用于零售武器（以及激光波，只有 Ares 创建）：

- 构造函数首先接收启动源，然后接收目标。
- 当目标保持在射程内时，波会持续跟踪：磁控管向所有者的 InRange 询问发射它的插槽，其他波将武器的 `Range` 与所有者-目标 3D 距离超过 2 的平方根进行比较（库存规则是固定的 2172 个lepton）。光束从该槽的 FLH 引出。
- 对于每种波类型，具有 `AmbientDamage` 的武器会在波更新之前损坏先前更新记录的单元；伤害使用发射的武器，而不是所有者当前的主要武器。没有它的武器毫无作用。
- 每次射击都会产生激光波（`TechnoClass_Fire_OtherWaves 10056E60`，钩子`0x6FF5F5`），取代发射者的波链接。它的构造函数将两个端点推过对方 5%，并记录梁下的单元格一次；它永远不会再更新。每帧都会损坏这些单元格，然后其强度从 160 下降 6，最后降至 32 以下（22 帧）。它被绘制为 Sonic 多边形，根据强度或武器的 `Wave.Color`/`Wave.Intensity`（默认 64,0,96 和 0,0,0，库存混合）使红色和蓝色变亮，始终为细节级别 2。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_weapon.rs`：按键（WeaponTypeExt构造函数`100548B0`、`LoadFromINIFile 10055520`）； `Bolt.ParticleSystem` 由`rules/native_processing.rs` 中的有序处理器找到。
- `sim/combat/radiation_beam.rs`：SpawnRadBeam 的 Ares 钩子（`10056010`/`10056080`、gamemd `0x6FD64A`/`0x6FD79C`）；演示解决了房屋颜色（+0x56F9）。
- `sim/combat/electric_bolt.rs`、`render/electric_bolt.rs`：CreateBolt 以及螺栓颜色和粒子挂钩（`10056350`、`100561F0`..`100562C0`）。
- `sim/combat/world_fire.rs`：分离轨道炮（`1004D0C0`/`1004D0F0`）。
- `sim/world/mod.rs`、`sim/world/techno_ai.rs`、`sim/wave.rs`：CreateWave (`10055160`)、WaveClass_Update (`100571A0`)、Update_Beam (`10057290`) 和 DamageCell (`10056FA0`)；拥有者的波槽是实体上的TechnoExt+8。
- `sim/combat/world_fire.rs`：TechnoClass_Fire_OtherWaves (`10056E60`) 的激光臂； `sim/wave.rs` 保存激光类型的构造函数和 Draw_NonMagnetic 几何形状（`0x75E950`、`0x761640`）。
- `app/presentation/fire_effects.rs`、`render/wave_geometry.rs`、`render/terrain_surface_lines.wgsl`：GetWaveColorData (`10055270`) 和ModifyWaveColor (`10055920`) 作为表面线模式11，以及89999 表夹(`100570B0`)。激光器：Draw_Laser (`0x7609E0`) 为 `WavePolygon::Laser`，带有 WaveClass_Draw_Colors/Draw2/Draw3 (`10057080`/`10057000`/`10057040`) 和 Draw_NodLaser_Details (`10057120`)。

## 未移植 <a id="not-ported"></a>

这个链条上什么都没有。 Ares 激光波穿过共享的连续 Z 光栅； Draw_Laser 的环形包裹 Z 分支（插图 2）仅保留用于测试，就像 Sonic 和 MagBeam 一样。
