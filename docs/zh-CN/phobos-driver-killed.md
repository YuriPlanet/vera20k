# 驾驶员被杀时的乘客处理 (`DriverKilled.*`)

Phobos 允许载具决定：在被动所属方接管导致驾驶员死亡时，剩余乘客是否留在
车内；以及下车的乘客是被直接摧毁还是正常弹出。

```ini
[CombatDamage]
DriverKilled.KeptPassengers=false      ; Valueable<bool>
DriverKilled.KillPassengers=false      ; Valueable<bool>

[SOMETECHNO]
DriverKilled.KeptPassengers=           ; Nullable<bool>，回退到 [CombatDamage]
DriverKilled.KillPassengers=           ; Nullable<bool>，回退到 [CombatDamage]
```

## 行为

- `TechnoExt::ApplyKillDriver`（`Ext/Techno/Body.cpp:930-1017`，对应
  `100458F3..10045953` 的驾驶员更换逻辑）在移除操作员之后读取这两个键
  （`_ANY_` 移除队首，`Operator.Types=` 移除首个匹配者）。
- 若新所属方是被动方（`MultiplayPassive=yes`）且
  `KeptPassengers.Get(global)` 为真，则跳过乘客处理，所有剩余乘客留在车内。
- 否则每名剩余乘客通过 `depart_cargo_head` 离开。若
  `KillPassengers.Get(global)` 为真，则每次离开都直接记录摧毁
  （`record_kill_and_uninit`），不执行 `EjectRandomly` 放置尝试或抽取；否则
  走原版弹出逻辑。
- 类型键是 `Nullable<bool>`，未设置时回退到对应的 `[CombatDamage]` 全局键，
  两者默认均为 `no`。

## VERA20K 中的归属

- `rules::phobos_driver_killed::PhobosDriverKilled` 与
  `ObjectType::phobos_driver_killed` 保存类型键；
  `rules::phobos_globals::PhobosGlobals::{driver_killed_kept_passengers,
  driver_killed_kill_passengers}` 保存全局键。
- `sim::vehicle_theft::driver_kill::Simulation::ares_replace_driver` 在移除
  操作员之后、且 `rules.phobos()` 开启时应用两个生效值。
- 规则摘要部分 `phobos-driver-killed-v1` 覆盖两个键，并在 Phobos 生效且取值
  偏离默认值时折叠全局与各类型值。
- 回归测试位于 `sim::vehicle_theft::driver_kill::tests`。

## Ares 驾驶员更换路径

- **Ares 驾驶员更换链路。** Phobos 仅在替换 Ares 3.0/3.0p1 的 `KillDriver`
  地址时挂入 `ApplyKillDriver`（`Misc/Hooks.Ares.cpp:486-487,622-623`）；
  没有这条 Ares 链路的原生 Phobos 同样不会走到乘客处理。VERA20K 因此在
  Ares 驾驶员更换路径 `ares_replace_driver` 内应用这些键：`[Phobos] Phobos=no`
  时即使发生驾驶员更换也会忽略它们；Phobos 开启但没有驾驶员更换时它们保持
  休眠。
