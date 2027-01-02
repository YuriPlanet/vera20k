---
layout: default
title: "武器战斗参数"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 武器战斗参数

这组 Phobos 键值调整武器及其开火路径：武器装填的随机延迟范围、飞碟激光环绕半径、特斯拉电弧的绘制与细分深度，以及 `AmbientDamage=` 单独的弹头与目标规则。任意一个键存在都会开启 Phobos；`[General] Phobos=no` 时它们全部保持原版行为。

## 武器装填随机延迟

```ini
[CombatDamage]
ROF.RandomDelay=0,2             ; 整数或 low,high 范围（游戏帧），默认 0,2
[Weapon]
ROF.RandomDelay=                ; 同上；不设置则继承 [CombatDamage]
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[CombatDamage] ROF.RandomDelay` | `0,2` | 武器装填完成时叠加到 `ROF=` 上的随机延迟帧数范围 |
| `[Weapon] ROF.RandomDelay` | 继承全局 | 该武器自己的范围；`none` 清除 |

原版 `TechnoClass_RearmDelay` 在 `0x006FD0B0` 抽取 `RandomRanged(0, 2)` 作为装填抖动。Phobos 的 `TechnoClass_RearmDelay_ROF` 钩子（`0x006FD0B5`）保留这次抽取，并用 `GetRangedRandomOrSingleValue(ROF.RandomDelay)` 的结果替换它：单个数值（或 low 不小于 high 的范围）直接使用，`low,high` 范围会再抽一次 `RandomRanged(low, high)`——因此默认的 `0,2` 范围会消耗两次抽取。连发中的 `RandomRanged(3, 5)` 以及老兵、驻军、掩体倍率均不变。

## 埋设 C4 后开火

开启 Phobos 后，副武器为 C4 的步兵（如谭雅、海豹部队）埋好炸药后可以立刻开火。原版把埋设当作该武器连发中的一发，要等 `RandomRanged(3, 5)` 帧。Phobos 的 `TechnoClass_RearmDelay_BurstDelays` 钩子（`0x006FD05E`）让尚未开始的连发没有延迟，也不抽随机数。已经开始的连发，以及没有副武器的步兵（如心灵突击队）不受影响。此行为没有对应的键。

## 飞碟激光半径

```ini
[Weapon]
DiskLaser.Radius=240            ; 浮点数（leptons），默认 240
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[Weapon] DiskLaser.Radius` | `240` | 飞碟蓄力激光围绕飞碟画出的圆环半径 |

原版 `DiskLaserClass` 按半径 240 的 16 项 `RING` 表取点。Phobos 的 `DiskLaser_Circle` 钩子（`0x4A757B`）改为把 16 项 `Cos16Sects`/`Sin16Sects` 乘以武器半径并向零截断；原版值 `240.0` 仍使用原来的 `RING` 表。圆环只用于蓄力激光的线段端点和音效位置，不影响伤害。

## 特斯拉电弧的绘制与细分

```ini
[Weapon]
Bolt.Disable1=no                ; 布尔，默认 no（外弧 1）
Bolt.Disable2=no                ; 布尔，默认 no（外弧 2）
Bolt.Disable3=no                ; 布尔，默认 no（中心弧）
Bolt.Arcs=8                     ; 整数，默认 8
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[Weapon] Bolt.Disable1` | `no` | 不绘制第一条外弧 |
| `[Weapon] Bolt.Disable2` | `no` | 不绘制第二条外弧 |
| `[Weapon] Bolt.Disable3` | `no` | 不绘制中心弧 |
| `[Weapon] Bolt.Arcs` | `8` | 电弧的细分深度 |

`EBolt::Draw` 用一条随机折线绘制两条外弧和一条中心弧，在栈深度小于 8 时把长于 64 的片段继续细分（`0x4C20BC`）。Phobos 的 `EBoltExt` 在电弧创建时复制 `Bolt.Disable1..3` 与 `Bolt.Arcs`（`Ext/EBolt/Body.cpp`），在 `0x4C24C3`、`0x4C25D0`、`0x4C26D5` 处（外弧 1、外弧 2、中心弧）跳过被禁用的弧，并把 `0x4C20BC` 的深度比较换成 `Bolt.Arcs`。`Bolt.Arcs=0` 时每条弧只画一段直线且不消耗细分随机数。`Bolt.Color*` 的颜色仍作用于剩下的弧。

## 穿透伤害的弹头与目标

```ini
[General]
AmbientDamage.IgnoreTarget=false ; 布尔，默认 false
[Weapon]
AmbientDamage.Warhead=           ; WarheadType；不设置则继承 Warhead=
AmbientDamage.IgnoreTarget=      ; 布尔；不设置则继承 [General]
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[General] AmbientDamage.IgnoreTarget` | `false` | 武器的 `AmbientDamage=` 是否跳过武器自己的主目标 |
| `[Weapon] AmbientDamage.Warhead` | 继承 `Warhead=` | 穿透伤害使用的弹头；`none` 清除 |
| `[Weapon] AmbientDamage.IgnoreTarget` | 继承 `[General]` | 单个武器的覆盖值 |

穿透伤害（`AmbientDamage=`）走两条路径：磁轨炮的线段伤害（`TechnoClass::FireAt` 的 `IsRailgun` 分支，`0x0070C690`）和音波武器的逐格受击遍历（`WaveClass::DamageArea`，`0x0075F330`）。Phobos 的 `AmbientDamage_Warhead` 钩子替换 `0x70CBDA` 处读取的 `Warhead=`；`WaveClass_DamageArea_AmbientDamageWarhead` 替换 `0x75F39D` 处读取的值（音波中同一个值也用于墙体判定）。名字找不到已加载弹头时，Phobos 的 `Nullable<WarheadTypeClass*>::Read` 使用 `Find` 而非 `FindOrAllocate`，读取失败（保持未设置），因此回退到武器自己的 `Warhead=`。

`AmbientDamage.IgnoreTarget=yes` 时，磁轨炮的 `TechnoClass_Railgun_AmbientDamageIgnoreTarget1`（`0x70C862`）在距离判定和加入命中列表之前跳过与武器主目标相同的对象，`...IgnoreTarget2`（`0x70CA8B`）跳过“线段未命中仍补打目标”的块；音波的 `WaveClass_DamageArea_AmbientDamageIgnoreTarget`（`0x75F415`）跳过目标的 `ReceiveDamage`。武器本身的普通子弹伤害不受影响。

## VERA20K 的实现位置

- `rules/weapon_type.rs`、`rules/ruleset/general.rs`、`rules/phobos_globals.rs`：键值本身，均用 Phobos 读取器读取，因此任意一个键都会开启 Phobos；`RuleSet::phobos()` 关闭时访问器返回原版值。
- `sim/combat/rof.rs`：`get_rof` 先消耗原版那次抽取，再使用单值或一次 `RandomRanged(low, high)`；`sim/combat/world_fire.rs` 只在 Phobos 开启时传入解析后的范围。
- `sim/world/disk_laser.rs`：`disk_laser_ring` 与 `tick_disk_lasers`。
- `sim/combat/electric_bolt.rs`、`app/presentation/electric_bolts.rs`、`render/electric_bolt.rs`：电弧出生数据携带弧禁用掩码与细分上限。
- `sim/combat/railgun.rs` 与 `sim/world/sim_combat_commit.rs`（音波受击者）：穿透弹头与目标跳过。
- `rules/ruleset/config_hash.rs`：`phobos-rof-random-delay-v1`、`phobos-weapon-combat-settings-v1`、`phobos-ambient-damage-ignore-target-v1` 仅在 Phobos 开启且取值不同于构造函数默认值时进入联机规则摘要。

## 残余差异

- Phobos 把上一次的飞碟半径和 16 个 `DrawCoords` 缓存在类静态变量里，仅在半径变化时重建圆环，因此使用过自定义半径后再回到 `240.0` 时，索引 15 保持 -53 而非原版的 -54（1 像素）。VERA20K 每次开火按武器半径重建圆环，只有恰好 `240.0` 才使用原版表；差异仅是一个圆环段端点的 1 像素。
- Phobos 直接把 `Bolt.Arcs` 写进深度比较，而待处理片段栈只有 8 项；原版大于 8 时会发生栈越界。VERA20K 将细分深度上限限制为 8。
- Phobos 直接在加载时按 READ 记录的原始结果判断；VERA20K 读取已合并的 INI，若较早层给出有效弹头而后层覆盖为不存在名字，VERA20K 回退 `Warhead=`，而 Phobos 会保留先前已解析的弹头指针。