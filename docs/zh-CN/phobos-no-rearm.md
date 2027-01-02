# 停止装填与停止装弹

`NoRearm.*` 与 `NoReload.*` 会在单位处于 EMP、停机或被超时空武器锁定期间冻结正在运行的装填计时器或弹药装填计时器。

| 键 | 作用域 | 默认值 |
|---|---|---|
| `NoRearm.UnderEMP=` | `[General]`、`[TechnoType]` | `no` |
| `NoRearm.Temporal=` | `[General]`、`[TechnoType]` | `no` |
| `NoReload.UnderEMP=` | `[General]`、`[TechnoType]` | `no` |
| `NoReload.Temporal=` | `[General]`、`[TechnoType]` | `no` |

类型键为 `Nullable<bool>`，未设置时回退到对应的 `[General]` 值（`Ext/TechnoType/Body.cpp:1054-1057`、`Ext/Rules/Body.cpp:383-386`）。

```ini
[General]
NoRearm.UnderEMP=yes
NoReload.UnderEMP=yes

[TankType]
NoRearm.Temporal=yes
```

## 行为

- `TechnoExt::UpdateRearmInEMPState`（`Ext/Techno/Body.Update.cpp:866-880`，在 `:23` 的 `OnEarlyUpdate` 调用）：当 `NoRearm.UnderEMP` 为真且单位处于 EMP 或停机时冻结装填计时器；`NoReload.UnderEMP` 为真时冻结弹药装填计时器。每次执行冻结都会对进行中的计时器（`InProgress`：已启动且当前帧还有剩余时间；已到期的计时器不冻结）执行 `StartTime++`。
- `TechnoExt::UpdateRearmInTemporal`（`:882-895`，经 `TemporalClass_AI @ 0x71A88D`）：对超时空武器的目标使用 `*.Temporal` 键执行同样的冻结，只要其扭曲剩余时间仍大于 0。

## VERA20K 中的归属

- `rules::object_type::ObjectType::{phobos_no_rearm_under_emp, phobos_no_rearm_temporal, phobos_no_reload_under_emp, phobos_no_reload_temporal}`。
- `rules::phobos_globals::PhobosGlobals::{no_rearm_under_emp, no_rearm_temporal, no_reload_under_emp, no_reload_temporal}`。
- `sim::phobos_no_rearm` 基于 `RearmTimer::delay_one_frame` 与 `GameEntity::delay_ammo_reload_one_frame` 提供两个 `Simulation` 入口。
- `sim::temporal::temporal_update_head` 在 `remaining > 0` 返回前调用超时空分支；`sim::world::techno_ai::common_body::techno_common_post` 在发现更新之后、Ares EMP 恢复之前调用 EMP 分支。
- 规则摘要部分 `phobos-no-rearm-v1` 覆盖四个键，在 Phobos 生效时折叠全局与各类型覆盖值。
- 测试位于 `sim::combat::no_rearm_tests`。

## 兼容说明

- 两种冻结都与 Phobos 的 `StartTime++` 锚点递增一致，但仅针对进行中（已启动且未到期）的计时器；原版计时器仍为普通倒计时，不引入单独暂停状态。
- 超时空冻结只走尚未完成的扭曲路径；扭曲结束或提前释放后，目标按原有逻辑被抹除或释放计时器。
