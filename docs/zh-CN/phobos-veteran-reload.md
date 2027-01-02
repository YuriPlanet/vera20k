# 晋升后的装填速度

`VeteranReload=` 与 `VeteranEmptyReload=` 是 `Nullable<double>` 倍率。当晋升后的单位拥有 Phobos 的 `RELOAD` / `EMPTY_RELOAD` 额外能力时，它们会缩放 `StartReloading` 的装填时长。

| 键 | 作用域 | 默认值 |
|---|---|---|
| `VeteranReload=` | `[General]`、`[TechnoType]` | 全局 `1.0`；类型键继承全局 |
| `VeteranEmptyReload=` | `[General]`、`[TechnoType]` | 未设置，回退到 `VeteranReload` |

```ini
[General]
VeteranReload=0.8

[TankType]
VeteranAbilities=RELOAD
EliteAbilities=EMPTY_RELOAD
VeteranReload=0.5
VeteranEmptyReload=1.25
```

Phobos 在 `Ext/TechnoType/Body.cpp:1062-1063` 读取类型键（声明 `Body.h:293-294`，构造 `Body.h:725-726`），在 `Ext/Rules/Body.cpp:388-389` 读取全局键（`Body.h:808-809`）。在 `StartReloading` 的两个时长交接点 `0x6FB0CF`（空弹夹）和 `0x6FB14C`（普通），`ScaleReloadDurationForVeterancy`（`Ext/Techno/Hooks.Firing.cpp:1180-1220`）会保持非正时长以及未拥有对应能力的等级不变；否则时长为 `max(1, SafeMultiply(duration, multiplier))`，乘积截断到 `i32`。空弹夹分支按“类型 `VeteranEmptyReload` → 全局 `VeteranEmptyReload` → `VeteranReload`”回退；普通分支按“类型 `VeteranReload` → 全局 `VeteranReload`”回退。关闭 Phobos 时两个键均不生效。

## VERA20K 中的归属

- `rules::phobos_globals::PhobosGlobals::{veteran_reload, veteran_empty_reload}`。
- `rules::object_type::ObjectType::{phobos_veteran_reload, phobos_veteran_empty_reload}`。
- `sim::game_entity_state`：`GameEntity::start_reloading_ammo_with_rules` 与 `scale_reload_for_veterancy`；`transport_reloaders::start_reloading_ammo_with_shared` 使用带规则的入口。
- Phobos 生效且取值偏离默认时，由规则摘要部分 `phobos-veteran-reload-v1` 覆盖两个键。
