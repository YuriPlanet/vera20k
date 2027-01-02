# 狂暴任务

`[CombatDamage] BerzerkMission=` 指定目标被 Psychedelic 弹头击中进入狂暴后排队执行的任务。默认 `Hunt`。

```ini
[CombatDamage]
BerzerkMission=Area Guard
```

Phobos 将其作为 `Valueable<Mission>` 读取（`Ext/Rules/Body.cpp:615`，`Ext/Rules/Body.h:513,1010`，构造默认 `Hunt`），通过 `[MissionControl]` 名称表解析：空白或未知名称保留原值。

## 原生证据

原版在 `0x701DAE` 排队 Hunt（`push 0; push 0xF; call vt+0x1E8`）。Phobos 替换这六个字节（`Ext/Techno/Hooks.ReceiveDamage.cpp:543-553`，返回 `0x701DBA`），改为 `SetDestination(NULL, false)`（vt+0x480 模式 0，清空 NavCom 并保留 NavQueue）再调用 `QueueMission(BerzerkMission, false)`。`MissionClass::Queue_Mission @ 0x005B35E0` 在 `commence_now=0` 时只写入队列条目即返回，不立即开始执行，与 VERA 的延迟队列一致。目标本身由前面 `0x701DA0` 的 `vt+0x3C8(0)` 清除，原版与 Phobos 都会执行。

## VERA20K 中的归属

- `rules::phobos_globals::PhobosGlobals::berzerk_mission`。
- `sim::combat::world_receiver` 提交狂暴后处理：清除目标，调用 `Simulation::assign_destination_keeping_queue`（仅 Phobos，传 `None`），再排队配置的任务（关闭 Phobos 时为 Hunt）。
- 规则摘要部分 `phobos-berzerk-mission-v1` 在 Phobos 生效且任务非默认时折叠。
- 测试位于 `sim::combat::combat_tests::damage_response_tests`。
