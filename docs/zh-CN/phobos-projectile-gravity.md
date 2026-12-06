---
layout: default
title: "可选的 Phobos 弹丸重力"
lang: zh-CN
---

# 可选的 Phobos 弹丸重力

用 `--features phobos` 构建后，可为弹丸单独指定弹道重力，取代全局取值。

```ini
[SOMEPROJECTILE]              ; a [Projectiles] entry
Gravity=                      ; double，默认取 [General] Gravity=（原版 6）
```

该键是 Phobos 的 `Nullable<double>`：空值、`<default>` 或无效值都视为未设置，弹丸改用 `[General] Gravity=`。对 `Floater=yes` 的弹丸，Phobos 的 `BulletTypeExt::GetAdjustedGravity` 会把生效的取值减半。

## 原生位置

原版在弹道弹丸需要用到的地方加载整数 `[General] Gravity=`（`Rules+0x16B8`），并在 `0x0048ACF0` 为 Floater 返回其一半。Phobos 的 `ApplyGravity` 系列钩子改为加载调整后的值：

| 钩子 | 位置 | VERA20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`，飞行步骤 | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`，InRange 的弧线射程 | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`，发射 | `sim/combat/world_fire.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`，规则加载期的 `Speed` | `rules/native_processing.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`，开火时的速度 | `sim/projectile/launch.rs` |

弹片子体各自携带所属弹丸的取值。飞行步骤钩子只替换 `0x004671B9` 处的那次加载：`Floater=yes` 的炮弹仍会在 `0x004671C3` 丢弃该值并调用 `0x0048ACF0`，因此飞行途中不论 `Gravity=` 写什么，Floater 都按规则重力的一半下落。其余钩子替换整个 Floater 判断，改用类型值的一半。

来源：`src/Ext/BulletType/Body.cpp` 与 `src/Ext/Bullet/Hooks.cpp`（作者 secsome），WeaponType 一侧的钩子在 `src/Ext/WeaponType/Hooks.cpp`。

## 残留

- `TechnoClass_FireAngle_6FDA00_ApplyGravity`（`0x006FDAA6`）：VERA20K 未移植 `TechnoClass` 的虚函数 `+0x2C8`（`0x006FDA00`），因此该位置没有自己的重力取值。
- `BuildingClass_Mission_Missile_ApplyGravity`（`0x0044D074`、`0x0044D264`、`0x0044D2AE`）：这些位于 Mission_Missile 的非筒仓分支，VERA20K 未移植（`sim/world/techno_ai/building_missile.rs`）。
- 被浮点解析成无穷的 `Gravity=`（如 `1e39`）按未设置处理；Phobos 会让该无穷值进入它的 x87 运算。
