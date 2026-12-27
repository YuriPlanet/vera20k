---
layout: default
title: "免排队进出载具或建筑"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 免排队进出载具或建筑

Phobos 允许步兵或车辆无需排队即可快速上下运输载具，或进入/离开可吸收
乘客的建筑。此功能只作用于 `Passenger` 逻辑，不影响 `Occupier` 驻军，
也不改变 Ares 隧道建筑的原版行为。

```ini
[General]
NoQueueUpToEnter=true          ; 布尔值，默认 false
NoQueueUpToUnload=true         ; 布尔值，默认 false
NoQueueUpToEnter.Buildings=    ; 布尔值，默认继承 NoQueueUpToEnter
NoQueueUpToUnload.Buildings=   ; 布尔值，默认继承 NoQueueUpToUnload
NoQueueUpToEnter.BoardDistance=384 ; 整数，默认 384

[VehicleTypes]
NoQueueUpToEnter=              ; 布尔值，默认继承 [General].NoQueueUpToEnter
NoQueueUpToUnload=             ; 布尔值，默认继承 [General].NoQueueUpToUnload

[BuildingTypes]
NoQueueUpToEnter=              ; 布尔值，默认继承 [General].NoQueueUpToEnter.Buildings
NoQueueUpToUnload=             ; 布尔值，默认继承 [General].NoQueueUpToUnload.Buildings
NoQueueUpToEnter.BoardDistance= ; 整数，默认继承 [General].NoQueueUpToEnter.BoardDistance
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[General] NoQueueUpToEnter` | `false` | 全局启用免排队进入 |
| `[General] NoQueueUpToUnload` | `false` | 全局启用免排队离开 |
| `[General] NoQueueUpToEnter.Buildings` | 继承 `NoQueueUpToEnter` | 全局建筑开关 |
| `[General] NoQueueUpToUnload.Buildings` | 继承 `NoQueueUpToUnload` | 全局建筑开关 |
| `[General] NoQueueUpToEnter.BoardDistance` | `384` | 立即进入的最大 XY 距离（leptons） |
| `[VehicleTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | 继承 `[General]` | 按载具覆盖 |
| `[BuildingTypes] NoQueueUpToEnter` / `NoQueueUpToUnload` | 继承 `[General].*.Buildings` | 按建筑覆盖 |
| `[BuildingTypes] NoQueueUpToEnter.BoardDistance` | 继承 `[General]` | 按建筑覆盖登车距离 |

启用后，已处于 `Enter` 任务且以运输载具或建筑为目标的乘客，在同一帧内
若满足原生 `IsCloseEnoughToEnter`（XY 距离与 Z `< 104` 均小于
`BoardDistance`）且 `CanEnterNow` 允许，会直接登车/进入。距离不足时，
乘客会被指派到附近格并进入 `Move`；免排队卸载则在同一帧弹出所有乘客，
同时保留炮塔乘员/保留乘员计数规则；首次弹出发生在水面检查之前，在水域上
会播放一次离开音效、切回 pick-exit 状态并在后续帧重试。悬停点击动作、每次
卸载仅一次的 `LeaveTransportSound`、出口受阻时的散布、`EnteredBy` 事件，以及
点击免排队吸收建筑时的 `VoiceEnter` 语音选择均按 Phobos 还原。若运输载具已有
优先链接导致 `CanEnterNow` 拒绝登车，会清除该链接的目的地与双向无线电联系，
并按 `0x6F4C50` 的条件令其改为前往运输载具所在格执行 `Move`。
`Grinding=yes` 的吸收建筑不会被排除在免排队进入之外：当其 `CAN_LOAD` 允许时，
`Eaten` 载具会登乘而不是被研磨。乘客仍有剩余规划节点时，登车不会清空其
目的地，与 `DoEnterNow` 一致。

已知残差：VERA 没有 `FrozenStill`、`SetSpeedPercentage(0)` 和
`ResetLocomotor` 的等价字段，因此登车乘客的持久速度不会清零；
`AmphibiousEnter`/`AmphibiousUnload` 尚未移植，按 false 处理。
成功快速登车后，VERA 会直接结束该对象本帧的 post-move 尾段，避免对刚
进入 Limbo 的对象执行边缘音效、散开、背负和武器尾段；Phobos 会返回原版
Foot 尾段。`[General] Phobos=no` 或玩家端 Phobos 关闭时保持原版行为。

原生钩子：`0x4DA8A0`（快速进入）、`0x6F4C50`（取消链接目的地）、
`0x73DC1E`/`0x73DC9C`（卸载循环与散布）、`0x51EE36`/`0x740375`（点击
动作）、`0x4DFC83`（生化反应炉寻路）、`0x44DCB1`（建筑卸载延迟）、
`0x519776`/`0x739FA2`（逐格进入）、`0x73F63F`（格子占用）与
`0x6FFD4C`（进入语音）。