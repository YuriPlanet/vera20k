---
layout: default
title: "坦克碉堡增强"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 坦克碉堡增强

原版 gamemd 的坦克碉堡按偶数宽度占地设计：载具先转向建筑，再被强制移动到建筑中心附近的子格点，离开时通过 `EmptyBunker` 的附近可走格搜索。Phobos 让奇数宽度占地直接使用占地中心，公开安装状态机的更新间隔，并允许跳过炮塔、武器和非 `Hover` `SpeedType` 的硬编码准入检查。

```ini
[General]
BunkerStateUpdateDelay=15          ; 游戏帧，默认 15

[BuildingType]                     ; rulesmd.ini 或地图类型数据
BunkerStateUpdateDelay=            ; 可选，默认继承全局值

[VehicleType]
BunkerableAnyway=false             ; 跳过静态准入检查
```

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `[General] BunkerStateUpdateDelay` | 15 | 安装状态处于 Idle 之后、Bunkered 之前时，`Mission_Repair` 的访问间隔 |
| `[BuildingType] BunkerStateUpdateDelay` | 全局值 | 按建筑覆盖 |
| `[VehicleType] BunkerableAnyway` | false | 与 `Bunkerable=yes` 一起使用时跳过炮塔、武器和非 `Hover` `SpeedType` 检查 |

奇数占地要求 X 轴和 Y 轴尺寸相等，例如 `2x2` 或 `3x3`；其他形状不受支持。宽度为奇数时，`BuildingClass::GetDockCoord` 返回建筑中心（`0x447BE3`），状态 1 不转向接近的载具（`0x459069`），状态 2 在载具停下后直接面向 South 并进入 `RotateInBunker`，而不是强制移动到子格点（`0x459101`）。出售、摧毁或手动卸载这类碉堡时，用 `GetMapCoords() + (-1, +1)` 和 `NearByLocation` 找到附近可走格，设置目的地并排队 Move，不启动 locomotor，也不强制 drive track（`0x4593C7`、`0x4596EC`）。之后仍会清除两侧链接并发送 BREAK。

`BunkerableAnyway=yes` 只绕过静态检查。载具仍需要 `Bunkerable=yes`；被寄生的载具和主 `Locomotor` 为 `Hover` 的载具仍会被拒绝，且主 `Locomotor` 必须是 Drive、Walk、Tunnel、Teleport 或 Jumpjet。没有炮塔或 `OmniFire=no` 的载具进入碉堡后仍会转身。这是 Phobos 的 `0x70FB73` 钩子，不是对碉堡链接的全面绕过。

安装状态机的状态所有者是 `BunkerRuntime`；`has_odd_foundation` 把每个奇数中心分支都限定在 `rules.phobos()` 下，所以未修改的零售数据仍按原版偶数占地行为运行。规则摘要会在存在 Bunker 建筑、且全局间隔不是 15 时包含全局间隔；在 Bunker 类型上的按类型间隔与该全局值不同，或存在 `BunkerableAnyway` 类型时也会包含相应值。

`[General] Phobos=no` 保持原版偶数占地停靠、15 帧维修节奏和原版准入检查。没有 `Phobos=` 键回答时，这些键本身会打开 Phobos 开关。
