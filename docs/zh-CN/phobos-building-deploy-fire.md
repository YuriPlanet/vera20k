---
layout: default
title: "可选的 Phobos 建筑部署开火"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 建筑部署开火

原版的 `DeployFire=` 与 `DeployFireWeapon=` 存在于科技类型，但只有单位在
`Mission_Unload` 的部署分支里使用它们；建筑的 `Unload` 从不检查这两个键。Phobos
让非 Factory 建筑也能通过自点击或部署命令进入 `Unload`，按武器对自身所在格开火。
部署后的重试间隔由 `DeployFireDelay=` 控制：

```ini
[GAPOWR]                      ; rulesmd.ini，BuildingType
DeployFire=yes                ; 布尔，原版键；建筑上由 Phobos 解释
DeployFireWeapon=0            ; 武器槽；省略时为原版默认 1，-1 表示 SelectWeapon
DeployFireDelay=14            ; 整数帧；省略时每次重试抽 RandomRanged(0, 2)+14
```

点击建筑自身（`BuildingClass_ObjectClickedAction_DeployFire`，钩子
`0x443459`）时，Phobos 先保留 Factory 的原生行为：不是主工厂就发
`Primary` 事件；只有 `Factory` 为空且 `DeployFire=` 为真才调用
`ClickedMission(Unload)`。建筑进入 `Mission_Unload` 后，钩子
`0x44E371`（`BuildingClass_Mission_Unload_DeployFire`）在 Factory、载员和
GapGenerator 的原生分支之后运行：

1. `!GapGenerator && DeployFire` 时，把目标设为自己的
   `GetCell()`；
2. `DeployFireWeapon >= 0` 直接取该槽，否则调用
   `SelectWeapon(own cell)`；
3. `GetFireError(cell, weapon, true)` 为 `ILLEGAL` 时
   `ForceMission(Guard)`，避免建筑永久停在 Unload；
4. 错误为 `OK` 且 `Fire` 成功、武器带 `FireOnce=` 时也
   `ForceMission(Guard)`（Turret 建筑的 Unload 不能可靠取消）；
5. 其余情况把 `DeployFireDelay` 的值（未写时
   `ScenarioClass::Random.RandomRanged(0, 2) + 14`）返回给调度尾声，作为
   下一次 `Unload` 派发的间隔；钩子的 `SkipGameCode`（`0x44E37F`）正是函数
   尾声，因此原版的 `Queue_Mission(Guard)` 被跳过，任务保持 `Unload`。

`DeployCommandClass_Execute` 的钩子 `0x730B09` 还允许玩家用部署键对选中的
建筑发 `Unload`；它要求建筑属于当前玩家、处于在线状态，并排除 Factory 与
GapGenerator。自点击与部署键最终汇入同一个 `Unload` 任务。

`DeployFireDelay` 是 Phobos 的 `BuildingTypeExt` 键，单独写它就会为该局选择
Phobos；只写原版的 `DeployFire=yes` 不会开启 Phobos，需同时设置
`DeployFireDelay` 或 `[General] Phobos=yes`。`[General] Phobos=no` 时本功能
完全关闭。

## VERA20K 的实现位置

- `rules/object_type` — BuildingType 的 `DeployFireDelay`（
  `Nullable<int>`，经 `phobos_read` 的每类型读取）及
  `building_deploy_fire_admitted()`（排除 Factory 与 GapGenerator）。
- `app/input/context_order/self_click.rs` — 自点击返回部署命令，悬停
  光标复用同一个自点击判定。
- `sim/world/world_commands.rs` — `DeployMcv` 对结构体转入 `Unload`。
- `sim/world/techno_ai/building_missions.rs` — `Mission_Unload` 的
  DeployFire 分支、`GetFireError`/`Fire`/`FireOnce` 处理与
  `ForceMission(Guard)` 出口。
- `sim/scenario_tests/world/techno_ai/building_missions_tests.rs` — 开火、
  `DeployFireDelay` 重试、`ILLEGAL`/`FireOnce` 强制 Guard 与 `Phobos=no`
  保持原版的场景测试。

## 残留差异

- 载有实际乘客的建筑仍先走原生的载员卸载分支；空的 `Passengers=` 容量不阻止
  DeployFire。`UnitAbsorb=` 只在 `InfantryAbsorb=` 扫描上已实现的现状不变。
- 建筑自己的格由 `Location` 直接换算（`packed_map_cell`），与单位分支使用的
  `own_map_cell`（需要 locomotor）不同；这是建筑没有 Foot locomotor 的原生
  事实。
- `DeployFireWeapon=-1` 的 `SelectWeapon` 只在真实武器与目标组合下走完整选择；
  规则层测试覆盖了读取，场景测试使用显式槽 0。
