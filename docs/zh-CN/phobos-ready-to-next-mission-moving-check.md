---
layout: default
title: "可选的 Phobos 任务结束移动判定"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 任务结束移动判定

原版在移动器报告仍在移动时拒绝结束当前任务，于是单位——包括不按格子行进的
Jumpjet 和悬浮单位——必须先停下才能接下一个命令。Phobos 把这次读取改为可配置。

```ini
[General]
ReadyToNextMission.MovingCheck=   ; 布尔，默认 false（跳过移动读取）
```

`UnitClass::Is_Ready_To_Commence @ 0x00744270` 在 `0x007442D6` 读取
`Is_Moving_Now`；`InfantryClass::Is_Ready_To_Commence @ 0x00521B60` 在
`0x00521BA7` 读取。Phobos 在这两个地址的钩子默认不询问移动器而直接回答
`false`，除非该键保留原版读取，或对象的排队任务是 `Unload`，或当前任务是
`Enter`、`Capture`、`Eaten`、`Sabotage`。
`[General] ReadyToNextMission.MovingCheck=yes` 恢复原版的延迟；Phobos 关闭时
该键不被读取。

来源：`0x007442D6` 与 `0x00521BA7` 的
`FootClass_ReadyToNextMission_MovingCheck`（`src/Misc/Hooks.BugFixes.cpp`，
钩子长度 6），以及 `src/Ext/Rules/Body.cpp` 中 `RulesExt` 读取的
`[General] ReadyToNextMission.MovingCheck`。单独这个键就会为该局开启 Phobos。

## VERA20K 的归属

- `rules/ruleset/general.rs` — 该键，默认 false。
- `rules/ruleset/country_side.rs` — `ready_to_next_mission_moving_check`，
  Phobos 关闭时回答原版的延迟。
- `sim/mission/readiness.rs` — `unit_ready_to_commence` 与
  `infantry_ready_to_commence`，其中 `moving_check_applies` 负责钩子的例外；
  被跳过的读取不再需要移动器答案。
- `sim/mission/authority.rs` — `evaluate_ready` 每次就绪查询解析一次该值。

## 残留

- 只有移动读取可配置；其余就绪判定（部署锁存、开火与坠落状态、工厂接触和
  步兵 Doing）保持原版。
- Phobos 开启时默认对所有 Unit 和 Infantry 都取消延迟，不只 Jumpjet，这是钩子
  的行为。该值在 Phobos 开启时进入配置摘要，保留原版判定的对局会被拒绝。
