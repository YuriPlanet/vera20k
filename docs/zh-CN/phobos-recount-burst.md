# 重新计算连发

`RecountBurst=` 允许失去目标或切换武器的开火者重新计算保留的连发索引，并可选地重新进入装填。

```ini
[General]
RecountBurst=no

[TankType]
RecountBurst=yes
```

| 键 | 作用域 | 默认值 |
|---|---|---|
| `RecountBurst=` | `[General]`、`[TechnoType]` | 全局 `no`；类型键为 `Nullable<bool>`，继承全局 |

Phobos 在 `Ext/Rules/Body.cpp:382`（`Ext/Rules/Body.h:803`）读取全局键，在 `Ext/TechnoType/Body.cpp:1031` 读取类型键。类型键覆盖全局。

## 行为

- `TechnoExt::UpdateRecountBurst`（`Ext/Techno/Body.Update.cpp:544-566`，在 `:22` 的 `OnEarlyUpdate` 调用）：启用、无当前目标、保留的连发索引非零且上次记录的武器 `Burst != 0`，并且 `LastFireBulletFrame + max(ROF, 30)` 已过去时重置索引。剩余 ROF 为 `trunc(index / burst * ROF * ROFMultiplier) - max(ROF, 30)`；为正时写入 `ChargeTurretDelay = rof` 并按它启动装填计时器。
- `TechnoClass_FireAt_UpdateWeaponType`（`Ext/Techno/Hooks.Firing.cpp:609-633`，挂钩 `0x6FDD7D`）：在 FireAt 的 InLimbo 拒绝之前，若 `RecountBurst` 开启且本次发射的武器节与保存的上次武器不同、连发索引非零，则按上次武器重新计算索引。剩余 `trunc(index / burst * ROF * ROFMultiplier) - (frame - lastFireFrame)` 为正时重新装填并返回、不发射；否则重置索引。每次调用都会保存当前武器节。

## VERA20K 中的归属

- `rules::object_type::ObjectType::phobos_recount_burst`、`rules::phobos_globals::PhobosGlobals::recount_burst`。
- `sim::combat::burst::update_phobos_recount_burst`，在 `world::techno_ai::common_body::techno_common_post` 调用。
- `sim::combat::world_fire::emit_admitted_fire_with_launch` 在 `emission_stages::pre_launch_hooks` 之前应用换武器分支。
- `Seldom::phobos_last_weapon_type` 保存上次武器节。
- 规则摘要部分 `phobos-recount-burst-v1` 覆盖 `RecountBurst`，并折叠全局与各类型值。

## 兼容说明

- 正剩余时间会写入 `ChargeTurretDelay = rof` 并启动装填计时器，对应 Phobos 两处挂钩；不改动 `ChargeTurretTimer` 或装填中隐身锁存。
- 即使 `RecountBurst` 关闭，换武器分支仍会保存武器节，与挂钩一致。
