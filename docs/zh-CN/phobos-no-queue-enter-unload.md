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
若满足原生 `IsCloseEnoughToEnter`（XY 距离与 Z `< 208` 均小于
`BoardDistance`）且 `CanEnterNow` 允许，会直接登车/进入。距离不足时，
乘客会被指派到附近格并进入 `Move`；免排队卸载则在同一帧弹出所有乘客，
同时保留炮塔乘员/保留乘员计数规则；首次弹出发生在水面检查之前，在水域上
会播放一次离开音效、切回 pick-exit 状态并在后续帧重试。悬停点击动作、每次
卸载仅一次的 `LeaveTransportSound`、出口受阻时的散布、`EnteredBy` 事件，以及
点击免排队吸收建筑时的 `VoiceEnter` 语音选择均按 Phobos 还原。若运输载具已有
优先链接导致 `CanEnterNow` 拒绝登车，会先执行 `SetDestination(nullptr, true)`
清除该链接的目的地，再发送 `NotifyUnlink` 清除双向无线电联系。`0x6F4C50`
条件中的 `Destination == transport` 此时通常已不成立，因此不会改为 `Move`；
只有清空后目的地仍保留（例如 setter 未清除）且条件成立时，才按该 hook 使用
`SetDestination(cell, false)`（mode 0，保留 NavQueue）改为前往运输载具所在格
执行 `Move`。
`Grinding=yes` 的建筑仍保留逐格免排队进入路径：`Eaten` 载具到达且 `CAN_LOAD`
允许时会登乘而不是被研磨；自动 `FindBioReactor` 寻路则按 Phobos 跳过该候选，
见下。乘客仍有剩余规划节点时，登车不会清空其
目的地，与 `DoEnterNow` 一致。`DoEnterNow` 的实际顺序为：先执行登乘 Limbo
与 OnBridge 清理，再在不保留规划节点时清空目的地并清除 pending entry，最后
执行 `AddPassenger`；因此 Limbo 会按原版先向运输载具发送 BREAK。点击目标
为 Ares 隧道建筑时保持隧道原有的进入/动作结果，车辆点击不会被误判为研磨。
免排队建筑的光标覆盖只在 `CAN_LOAD` 返回 `ROGER` 时把 `Enter` 改为
`Grind`（Repair）；`NEGATORY` 情况仍返回 `NoEnter`，无应答（例如满员吸收建筑
返回 `None`）则保持基础动作，不会绕过 `CAN_LOAD`。

Phobos 的建筑寻路按 `0x4DFB28`（FindGrinder）与 `0x4DFC39`
（FindBioReactor）过滤免排队候选：启用 `NoQueueUpToEnter` 的候选若其类型
`Passengers > 0` 或属于 Ares 隧道，会被 FindGrinder 跳过；若其类型
`Grinding=yes` 或属于 Ares 隧道，会被 FindBioReactor 跳过。`CAN_LOAD` 与距离
计算仍在对每个候选询问之后进行，过滤只决定该候选是否参与最终选取。

Phobos 开启时，普通卸载（未启用 `NoQueueUpToUnload`）也使用 `0x73DC1E`/
`0x73DC9C` 钩子：成功弹出一名乘客后播放一次 `LeaveTransportSound`，若仍有
乘客且运输载具位于水面，则切回 pick-exit 并返回 1 帧延迟重试。弹出失败时无论
是否启用 `NoQueueUpToUnload`，都会对放回货物头部的乘客执行原版
`Undiscover`、散布当前格八邻格的友军，并且只有此前已成功弹出过乘客时才播放
离开音效。

已知残差：VERA 没有 `FrozenStill`、`SetSpeedPercentage(0)` 和
`ResetLocomotor` 的等价字段，因此登车乘客的持久速度不会清零；
`AmphibiousEnter`/`AmphibiousUnload` 尚未移植，按 false 处理，因此水面上的
`CanUnloadNow` 为 false，两条卸载分支都会按水面处理。成功快速登车后，VERA
会直接结束该对象本帧的 post-move 尾段，避免对刚进入 Limbo 的对象执行边缘
音效、散开、背负和武器尾段；Phobos 会返回原版 Foot 尾段。
`[General] Phobos=no` 或玩家端 Phobos 关闭时保持原版行为。

原生钩子：`0x4DA8A0`（快速进入）、`0x6F4C50`（取消链接目的地）、
`0x73DC1E`/`0x73DC9C`（卸载循环、声音与散布）、`0x51EE36`/`0x740375`（点击
动作）、`0x4DFB28`/`0x4DFC39`（建筑候选过滤）、`0x4DFC83`（生化反应炉寻路）、
`0x44DCB1`（建筑卸载延迟）、`0x519776`/`0x739FA2`（逐格进入）、`0x73F63F`
（格子占用）与 `0x6FFD4C`（进入语音）。