---
layout: default
title: "Phobos 备用 FLH 发射原点"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 备用 FLH 发射原点

本功能存在于所有构建中。只要规则或 Art 中出现任一 Phobos 备用 FLH 键，或者
`[General] Phobos=yes` 打开 Phobos，游戏就会启用它；Phobos 关闭时仍使用原版
发射原点（“残留”中列出一项例外）。相关键分别决定备用偏移跟随炮塔还是车体、
单位乘客能否从开顶运输载具的端口开火、可选的第六端口，以及单位类型按 burst
选择额外炮塔偏移。

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; 布尔值，默认 yes
AlternateFLH.ApplyVehicle=no      ; 布尔值，默认 no

[SOMETECHNO]                      ; TechnoType 的 Art 段
AlternateFLH.OnTurret=            ; 可空布尔值，未设置时用 [General]
AlternateFLH.ApplyVehicle=        ; 可空布尔值，未设置时用 [General]
AlternateFLH5=100,20,0            ; 可选的第六端口

[UNIT]                            ; VehicleType 的 Art 段
ExtraTurretCount=2                ; 整数，默认 0
ExtraTurretOffset0=0,40,0         ; CoordStruct，默认 0,0,0
ExtraTurretOffset1=0,80,0
BurstPerTurret=2                  ; 整数，默认 0
```

两个逐类型开关都是可空值：未设置或空值使用 `[General]` 默认，`yes`/`no`
为该类型显式指定。在上述任一层读取任一键都属于 Phobos 输入，会为该局打开
Phobos。`[General] Phobos=no` 会保持本功能关闭，启动设置是最终答案。存档、
回放和联机中的每一名玩家都会随规则携带相同的解析结果。

## `AlternateFLH.OnTurret`

该键作用于负发射索引选中的备用武器臂。为 `yes` 时，备用偏移使用炮塔朝向和
`TurretOffset=`；为 `no` 时保持相对车体。车体空间变换跳过 `TurretOffset=`
和炮塔相对旋转，改用车身朝向。

建筑或带 `Turret=yes` 的类型通过炮塔空间判定。因此建筑在默认 `yes` 下保持
炮塔空间，键为 `no` 时进入车体空间。建筑没有 locomotor，其车体空间点就是
世界 X 轴上的原始 FLH，而不是按作者设置的车身朝向旋转。

Phobos 下 `TurretOffset=` 是部分三轴坐标：`40` 等于 `40,0,0`，而 `100,20,30`
会移动 X、Y、Z。原版 gamemd 只保留 X。开火坐标、目标线和体素、SHP、建筑炮塔
绘制都使用这三个轴，并各自沿用原有的原版单位换算。

Phobos 开启时，普通（非负索引）武器在其类型既不是建筑也没有 `Turret=yes`
时同样使用车体空间。这来自 Phobos 的 `TechnoClass_GetFLH` 钩子传入
`allowOnTurret=true`，而 `GetFLHAbsoluteCoords` 仍然判断
`Turret || !isFoot`；没有第三个键控制它。Phobos 关闭时 VERA 保持原版变换。

## `AlternateFLH5`，第六端口

原版读取器为每个类型填充 `AlternateFLH0` 到 `AlternateFLH4`；缺失项默认使用
第一武器的 FLH，而不是零。`AlternateFLH5=` 是单独的可选项：缺失表示没有第六
端口，存在时即使是 `0,0,0` 也是真实的原点端口。仅读取该键就会打开 Phobos。
Phobos 之后还会继续读取 `AlternateFLH6`、`AlternateFLH7` 等，直到某个键缺失；
VERA 只读到 `AlternateFLH5`（见“残留”）。

开顶载具把从车头数起、从 1 开始的货物位置 `k` 映射到端口 `k-1`。因此第六名
乘客会询问 `AlternateFLH5`。在 VERA 中，超过第六个的位置仍是原版零 FLH；在
Phobos 下，若读到了 `AlternateFLH6` 及以后的键，这些位置就使用对应端口。
第六端口与第零到第四端口使用相同的炮塔/车体判定。

## `ExtraTurretCount`、`ExtraTurretOffsetN` 与 `BurstPerTurret`

这些是 `UnitType` 的 Art 键，不用于建筑或步兵。`ExtraTurretCount` 默认 0；只有
大于 0 时 Phobos 才读取编号的 `ExtraTurretOffset0..N-1` 和 `BurstPerTurret`。
每个偏移都是完整三轴 `CoordStruct`，默认 `0,0,0`。

对于 `ExtraTurretCount > 0` 且 `BurstPerTurret > 0` 的单位，burst 索引 `b`
对应的炮塔为：

```text
turIdx = (b / BurstPerTurret) % (ExtraTurretCount + 1) - 1
```

`turIdx < 0` 是原版炮塔，使用 `TurretOffset=`；`turIdx >= 0` 改用
`ExtraTurretOffset[turIdx]`。因此循环会各访问一次原版炮塔和每个额外炮塔，然后
重复。完整 burst 索引必须进入该计算：调用方不能先把它压缩成奇偶性；原版横向
镜像仍只使用奇偶性。

`ExtraTurretCount` 没有上限。VERA 只保存 ART 实际提供的非零编号偏移，并按索引排序；
缺失槽读取为 `0,0,0`，所以很大的 count 也不会分配大表。count 本身会进入模拟
配置哈希，选中的偏移和 `BurstPerTurret` 仍按上述公式工作。

## `AlternateFLH.ApplyVehicle`

该键从**运输载具**的 Art 段读取，绝不读取乘客的。开顶运输中的 Unit 乘客在
`yes` 时从载具的 `AlternateFLH[k-1]` 开火，`k` 是从车头数起、从 1 开始的
货物位置；`no`（默认）回退到乘客自己的武器 FLH。

Infantry 乘客不受 `AlternateFLH.ApplyVehicle` 影响，始终使用载具端口；载具的
`AlternateFLH.OnTurret` 仍决定该端口按炮塔空间还是车体空间变换。Aircraft
乘客保留自己的 FLH，因为 Phobos 只给 `UnitClass` 安装该覆盖。乘客自己的
`AlternateFLH.ApplyVehicle` 会被忽略。

Unit 载具本身也可以位于另一个开顶运输中。Phobos 调用
`pTransporter->GetFLH(-idx, ...)`，因此会继续经过该载具自己的 `UnitClass`
覆盖。VERA 遵循同一条链：先看直接载具；当该载具是 Unit 且位于另一个开顶运输
中、外层载具 `AlternateFLH.ApplyVehicle=yes` 时，转到外层载具。向外查找绝不会
进入为 `no` 的外层载具，即使更外层的载具为 `yes`。最终端口、位置、变换和朝向
来自最后进入的那层载具；乘客的瞄准朝向仍来自乘客自己。Infantry 乘客同样递归，
因为它的原版 GetFLH 也会询问运输载具。

## Burst 奇偶性

Phobos 开启时，备用武器臂和开顶载具端口跳过原版的 burst 奇偶横向镜像，因此
备用射击时横向偏移不会左右翻转。普通武器保留原版镜像。完整 burst 索引会保留
给 `BurstPerTurret`；只有镜像会把它压缩为奇偶性。

## 原版/Phobos 位置

- `Ext/Techno/Hooks.Firing.cpp` 安装 `UnitClass` 的 GetFLH 覆盖
  （vtable `0x7F5D20`），并读取载具的 `AlternateFLH.ApplyVehicle`；不查询
  乘客的扩展。
- 同一钩子读取负索引的 `AlternateFLHs` 项、应用 `AlternateFLH.OnTurret`、
  按 `turIdx` 选择 `ExtraTurretOffsetN`，并跳过 burst 奇偶镜像。
  `TechnoClass_GetFLH` 的钩子位于 `0x6F3AEB`。
- `Ext/UnitType/Body.cpp` 以 `ExtraTurretCount > 0` 为条件读取编号偏移和
  `BurstPerTurret`；`ApplyTurretOffsetUnit` 在 `TurretOffset` 与
  `ExtraTurretOffsets[turIdx]` 之间选择。
- `Ext/TechnoType/Body.cpp` 总是读取 `AlternateFLH0` 到 `AlternateFLH4`，每项
  默认使用第一武器 FLH；之后继续读取 `AlternateFLH5`、`AlternateFLH6` 等，
  直到某个键缺失。GetFLH 钩子会使用读到的每一项。
- `Ext/Techno/Body.Internal.cpp` 是 `GetFLHAbsoluteCoords`：仅当
  `allowOnTurret && (pType->Turret || !isFoot)` 时应用炮塔矩阵，并在该变换前
  应用选中的多炮塔偏移。
- `InfantryClass::GetFLH @ 0x00523250` 与 `CargoClass::IndexOf @ 0x00473500`
  提供原版开顶端口和货物位置。

## VERA20K 中的归属

- `rules/weapon_offsets.rs` — 保留的可空 Art 字段、可选第六端口、稀疏
  额外炮塔表及其访问器。
- `rules/object_type/queries.rs` — TechnoType 查询，包括
  `alternate_fire_flh_five()`、`extra_turret_count()`、`extra_turret_offset()`
  和 `burst_per_turret()`。
- `rules/native_processing/pass_techno.rs` — 只为 Vehicle 家族读取单位多炮塔键。
- `rules/ruleset/general.rs` — `[General]` 默认值和读取。
- `rules/ruleset/config_hash.rs` — Phobos 规则摘要中的全局和逐类型值。
- `util/flh_transform.rs` — 原版 X 偏移和 Phobos `CoordStruct` 偏移共用的
  三轴炮塔偏移变换。
- `sim/combat/fire_coord.rs` — 备用武器臂选择、车体空间朝向、第六端口、
  burst/炮塔选择、递归开顶载具端口及聚焦回归测试。

## 残留

- VERA 只读取到 `AlternateFLH5` 为止的备用端口。Phobos 还会继续读取
  `AlternateFLH6` 及以后的键，直到某个键缺失，因此在 Phobos 下，开顶载具中使用
  载具端口的第七名及以后的乘客（Infantry 乘客，或载具为
  `AlternateFLH.ApplyVehicle=yes` 时的 Unit 乘客）会从这些端口开火；在 VERA 中
  这些乘客仍使用原版零 FLH。
- Phobos 关闭时，VERA 仍会用已设置的 `AlternateFLH5` 回答端口 5，例如开顶载具
  的第六名 Infantry 乘客。原版 gamemd 没有第六端口，在此使用零 FLH。这只在
  `[General] Phobos=no` 或启动设置关闭 Phobos 时出现，因为否则该键本身就会打开
  Phobos。
