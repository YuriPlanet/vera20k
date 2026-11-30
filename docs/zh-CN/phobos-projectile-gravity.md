---
layout: default
title: "可选的Phobos弹丸重力"
lang: zh-CN
---

# 可选的Phobos弹丸重力 <a id="optional-phobos-projectile-gravity"></a>

[English](../phobos-projectile-gravity.md) · **简体中文** · [Deutsch](../de/phobos-projectile-gravity.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，为射弹提供自己的弹道重力，以代替全局重力。

```ini
[SOMEPROJECTILE]              ; a [Projectiles] entry
Gravity=                      ; double, defaults to [General] Gravity= (retail 6)
```

关键是 Phobos `Nullable<double>`：空、`<default>` 或无效值使其未设置，射弹使用 `[General] Gravity=`。Phobos的 `BulletTypeExt::GetAdjustedGravity` 将适用于 `Floater=yes` 射弹的值减半。

## 本地站点 <a id="native-sites"></a>

Retail 会在弹道弹需要的地方加载整数`[General] Gravity=` (`Rules+0x16B8`)，`0x0048ACF0` 会为漂浮物返回其中的一半。 Phobos 的 `ApplyGravity` 钩子改为加载调整后的值：

|钩|网站 |维拉20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`，飞行步骤 | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`，InRange 的电弧范围 | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`，发射 | `sim/combat/world_fire.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`, the rules-time `Speed` | `rules/native_processing.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`，射击速度 | `sim/projectile/launch.rs` |

弹片儿童携带着他们自己的弹丸的价值。飞行步挂钩仅替换`0x004671B9`处的负载：Floater外壳仍然丢弃`0x004671C3`处的值并调用`0x0048ACF0`，因此在飞行中，无论`Gravity=`说什么，Floater都会以规则重力的一半下落。其他挂钩替换整个 Floater 选择并使用一半的类型值。

来源：`src/Ext/BulletType/Body.cpp` 和 `src/Ext/Bullet/Hooks.cpp`（由 secsome 提供），WeaponType 挂钩位于 `src/Ext/WeaponType/Hooks.cpp` 中。

## 残差 <a id="residuals"></a>

- `TechnoClass_FireAngle_6FDA00_ApplyGravity` (`0x006FDAA6`)：VERA20K 不会移植`TechnoClass` 虚拟`+0x2C8` (`0x006FDA00`)，因此该站点没有自身的重力。
- `BuildingClass_Mission_Missile_ApplyGravity`（`0x0044D074`、`0x0044D264`、`0x0044D2AE`）：这些位于 Mission_Missile 的非发射井臂中，VERA20K 不移植（`sim/world/techno_ai/building_missile.rs`）。
- `Gravity=` 浮点解析使无限（例如 `1e39`）计数为未设置。 Phobos 将通过其 x87 算法计算无穷大。
