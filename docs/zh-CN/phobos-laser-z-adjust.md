---
layout: default
title: "可选 Phobos 激光 Z 深调整"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 激光 Z 深调整

激光和其他线状武器特效相对于开火单位以固定深度绘制。Phobos 为激光武器增加
了可配置的 Z 轴偏移（全局或按武器），用于在深度缓冲区中调整线条的 Z 深度，
而不改变它在屏幕上的绘制坐标。

```ini
[AudioVisual]                       ; rulesmd.ini
LaserZAdjust=40                     ; 单位 lepton，未单独设置键的武器使用的默认值

[WeaponType]                        ; rulesmd.ini，或地图自带的类型数据
LaserZAdjust=-20                    ; 该武器自己的 Z 轴偏移
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[AudioVisual] LaserZAdjust` | `0` | 所有未单独设置该键的武器的 Z 轴偏移，单位为 lepton |
| `[WeaponType] LaserZAdjust` | 跟随全局值 | 该武器激光的 Z 轴偏移，单位为 lepton |

武器自己的值优先于全局值，未设置时继承全局。`[General] Phobos=no` 会忽略
两个键。此偏移仅影响显示，不进入多人游戏规则摘要。

光棱塔的递光光束（`support_beam`，相连光棱塔之间传递的光束）不读取该键；
只有普通开火激光及其他线状武器特效会应用。VERA 将偏移加到线条的 Z 调整上，
不参与端点计算，因此即使数值很大或为负，也只会移动深度，不会改变激光的
坐标或端点（原版 Phobos 绘制路径在 `0x4BD096` 处有这样的问题：数值较大时
坐标也会一起变化）。

Phobos 钩住 `0x6FD3FD`（`Misc/Hooks.LaserDraw.cpp:56-62`），将
`WeaponTypeExt::LaserZAdjust.Get(RulesExt::Global()->LaserZAdjust)` 加到
`SpawnLaser` 的 ZAdjust 上。VERA 在
`rules::weapon_type::WeaponType::laser_z_adjust` 中读取同样的“类型优先、再取
全局”链，并在 `sim::combat::laser::create_with_options` 中加上该偏移。