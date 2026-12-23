---
layout: default
title: "可选 Phobos 开火动画更新"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 开火动画更新

武器的 `Anim=` 开火动画会在开火时创建于开火单位的炮口位置并附加到开火单位上，
但原版游戏中它的动画类型和位置之后不会跟随单位变化：单位转向后，
闪光仍停留在第一次开火时的朝向和炮口点。Phobos 可让开火动画在播放期间
跟随开火单位的朝向和炮口更新。

```ini
[AudioVisual]                       ; rulesmd.ini
FiringAnim.Update=yes               ; 未单独设置键的武器使用的默认值

[WeaponType]                        ; rulesmd.ini，或地图自带的类型数据
Anim.Update=no                      ; 该武器的开火闪光保持原版的固定位置
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[AudioVisual] FiringAnim.Update` | `no` | 所有未单独设置该键的武器使用的默认值 |
| `[WeaponType] Anim.Update` | 跟随全局值 | 设为 `yes` 时，每帧按开火单位的朝向和炮口更新开火动画的类型与位置 |

武器自己的值优先于全局值，未设置时继承全局。即使这些键写成 `yes`，
`[General] Phobos=no` 仍保持原版行为。只有确实播放了 `Anim=` 开火动画的武器
才会被跟踪。

动画存活期间，开火单位转向时会从武器的动画中选择新朝向对应的动画
（与开火时选择炮口闪光动画相同的按朝向选择方式）；朝向或炮口坐标变化时，
动画会移动到更新后的开火坐标。开启跟踪时，建筑作为开火单位也会被设为动画的
所有者，因此建筑的开火闪光同样会跟随。

此效果与 `Next=` 一起使用时可能出问题：`Next=` 会随时间改变动画类型，
而此功能会将其改回开火动画自身朝向对应的类型，导致动画可能无法正常结束。
在此功能之前写入的存档中，动画均按未跟踪加载（缺少 `AnimObject::firing_anim`
字段，读取为 `None`），因此这些动画仍保持原版的固定闪光。

原版开火尾部 `TechnoClass::Fire_At @ 0x006FF394` 在 `0x006FF42B` 检查
`WhatAmI`，仅对非建筑开火单位调用 `SetOwnerObject @ 0x00424B50`。Phobos 钩住
`0x6FF42B`（`Ext/Anim/Hooks.cpp:724-744`）并返回到 `0x6FF437`，因此
`Anim.Update` 解析为开启的开火动画会被标记，建筑开火单位也会获得所有者。
`AnimClass_AI_Early` 钩住 `0x423B95`（返回到 `0x423BC8`）并调用
`AnimExt::UpdateAsFiringAnim`（`Ext/Anim/Body.cpp:72-105`），重新读取所有者的
朝向和渲染坐标并刷新动画的类型与位置。VERA 在 `sim::anim_class::firing_anim::update_as_firing_anim` 中跟踪此事，由
`damage_consequences::admit_muzzle_anim` 经 `AnimObject::track_firing_anim`
装填，并在 `anim_class::ai::visit_anim` 中于普通动画门控之前运行。
所有者朝向使用其车体朝向，渲染位置使用共享的所有者中心。所有者类型不在规则中时，
动画仍跟随朝向并切换动画类型，但位置保持不变。