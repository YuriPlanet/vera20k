---
layout: default
title: "弹丸重力"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 可选：弹丸重力

每个 VERA20K 构建都带有这个扩展。当游戏按 Phobos 规则运行时
（`RuleSet::phobos()`）它才生效：`[General] Phobos=yes` 会打开它，任何
Phobos 键也会打开它，包括 `Gravity=` 本身。

```ini
[SOMEPROJECTILE]              ; [Projectiles] 中的一项
Gravity=12                    ; double；不写则用 [AudioVisual] Gravity=（零售版 6）
```

`Gravity=` 是 Phobos 的 `Nullable<double>`：小数按 Phobos 的 binary32
转换读取，并保留其精确的 binary64 值；`<default>`、`none` 和 `<none>` 清除
该值；键不存在、为空或无法解析时保持未设置。未设置时沿用原版的整数
`[AudioVisual] Gravity=`（零售版 6；`RulesClass` 构造函数默认 3）。
`Floater=yes` 的弹丸由 `GetAdjustedGravity` 把生效值减半；飞行步进随后
丢弃该结果，改按规则值的一半（见下文）。

## 原生位置

原版在所有弹道弹丸需要重力的地方读取整数 `[AudioVisual] Gravity=`
（`Rules+0x16B8`），`0x0048ACF0` 为 Floater 返回它的一半。Phobos 的
`ApplyGravity` 钩子改为读取调整后的值：

| 钩子 | 位置 | VERA20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`，飞行步进 | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`，InRange 的弧线可达判断 | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`，发射 | `sim/combat/world_fire.rs`、`sim/projectile/launch.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`，规则期的 `Speed` | `rules/native_processing/pass_families.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`，开火时的速度 | `sim/projectile/launch.rs` |
| `BuildingClass_Mission_Missile_ApplyGravity` | `0x0044D074`、`0x0044D264`、`0x0044D2AE`，EMP 炮的初速与仰角 | `sim/world/techno_ai/building_missile.rs` |

飞行步进的钩子只替换 `0x004671B9` 处的读取：Floater 弹丸仍会在
`0x004671C3` 丢弃类型值并调用 `0x0048ACF0`，所以飞行中 Floater 无论
`Gravity=` 写多少都按规则重力的一半下落。其他钩子替换整个 Floater 选择，
并使用类型值的一半。

Shrapnel 子弹携带各自弹丸的值，airburst/splits 路径也会把它传给生成的
弹丸。`EMPulseCannon=yes` 的 EMP 炮用 weapon 0 的弹丸值计算初速和弧线
仰角；没有 weapon 0 或没有弹丸时继续用规则值。

来源：`src/Ext/BulletType/Body.cpp`、`src/Ext/Bullet/Hooks.cpp`（作者
secsome），WeaponType 钩子在 `src/Ext/WeaponType/Hooks.cpp`，
Mission_Missile 钩子同样在 `src/Ext/Bullet/Hooks.cpp`。

## 配置身份

即使 Phobos 开关关闭，`Gravity=` 也进入多人规则身份：写入的 binary64 位
会被哈希，两个值不同的客户端会被拒绝，并指出不同的规则部分。

## 残余

- `TechnoClass_FireAngle_6FDA00_ApplyGravity`（`0x006FDAA6`）：
  `TechnoClass` 基类虚函数 `+0x2C8`（`0x006FDA00`）为建筑的 `FireAngle`
  计算炮管仰角；VERA20K 不运行这条表现路径，所以普通建筑经该 `FireAngle`
  的炮管仰角没有建模。EMP 炮自己的炮管仰角另行处理。它不参与
  弹丸计算：弹丸自身的仰角和速度来自 `FireAt`（`0x006FECB2`），并且已经
  使用类型重力。单位的炮管同样只是表现，不属于本功能的模拟链。
- 被 binary32 转换变成无穷的 `Gravity=`（例如 `1e39`）会保留在配置哈希中。
  VERA20K 在所有模拟路径中把它钳制为 `i32::MAX`
  （`2147483647`，binary64 `0x41df_ffff_ffc0_0000`，Floater 再减半），
  而不是按未设置处理。Phobos 会让无穷值进入 x87 运算；有限 x87 子集无法
  存储它，因此钳制让作者值保持有限且确定，而不是产生非有限弹丸状态。
  这是有意的数值策略，不是读取缺失。
