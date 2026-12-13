---
layout: default
title: "建筑变更所属时同步相链接单位"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 建筑变更所属时同步相链接单位

原版 `BuildingClass::ChangeOwner` 的无线电联系块
（`0x00448559..0x004486C8`）会向每个相链接单位发送 `NEED_TO_MOVE`（`0x13`）。
若单位回复 `ROGER`（`1`），且建筑带有 `WeaponsFactory=yes` 或单位位于其
停靠坐标，单位会随建筑一起变更所属；其他联系则收到 `RUN_AWAY`（`0x17`）
和 `OVER_OUT`（`3`）。这涵盖空指部停靠的飞机、重工内尚未出厂的载具、
维修厂上维修的载具、船坞内维修的船，以及进入 `Armory=yes` 建筑的单位。

Phobos 增加了全局开关和按建筑覆盖：

```ini
[General]
BuildingRadioLink.SyncOwner=true  ; 布尔值，默认 true

[BuildingType]
BuildingRadioLink.SyncOwner=      ; 布尔值，默认继承 [General]
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[General] BuildingRadioLink.SyncOwner` | `true` | 建筑变更所属时是否带走相链接单位 |
| `[BuildingType] BuildingRadioLink.SyncOwner` | 继承 `[General]` | 按建筑覆盖 |

`true` 保留原版的同步变更。设为 `false` 后，`0x4485DB` 的钩子会在某个
相链接单位回复 `ROGER` 后直接返回 `0x4486C8`：该联系既不会被带走，也不会
被遣散，循环继续处理下一个联系。未回复 `ROGER` 的联系以及非 `Foot` 对象，
会通过原生的空目标路径（`0x4485AA` → `0x65A970`）遣散，而该路径会落到第一个
联系槽；因此存在多个联系时，先前被跳过的联系也可能被这条消息遣散。建筑随后
单独变更所属。

与原版 Phobos 一致的已知副作用：设为 `false` 后，船坞修船期间变更船坞所属
可能让维修动画继续播放；修理的船只会进入 `enter` 状态，而维修厂上的载具
会保持 `sleep`。这些状态原本由被跳过的原版块清理。

`BuildingType` 键只从建筑段读取；写在其他类型上的同名键会被忽略，也不会
打开 Phobos。`<default>` 和 `none` 会清除按建筑覆盖。
`[General] Phobos=no` 与玩家端的 Phobos 设置都会保持原版行为。

原生钩子：`BuildingClass_SetOwiningHouse_SyncLinkedOwner` `0x4485DB`
（`SkipGameCode 0x4486C8`）。
