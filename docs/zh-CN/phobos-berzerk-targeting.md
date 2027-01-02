# 混乱状态单位索敌

`[CombatDamage] BerzerkTargeting=` 限制处于混乱（Berzerk）状态的单位可以攻击哪些所属方。取值为 `AffectedHouse` 列表（`owner`/`self`、`allies`/`ally`、`enemies`/`enemy`、`neutral`、`team`、`others`、`all`、`none` 或逗号组合），默认 `all`。

```ini
[CombatDamage]
BerzerkTargeting=enemies   ; 混乱单位只攻击敌方所属方
```

该键由 Phobos `Ext/Rules/Body.cpp:420` 读取（`Valueable<AffectedHouse>`，构造默认值见 `Ext/Rules/Body.h:846`）。只有混乱状态的单位攻击科技类型目标时才会检查；单元格和地形对象不经过此分支。关闭 Phobos 或保持默认 `all` 时，行为与原版一致。

`CanTargetHouse` 对同所属方返回 `owner`；目标为 `MultiplayPassive` 且列表包含 `neutral` 时返回真；否则按联盟关系检查 `allies` 或 `enemies`。`all` 允许所有所属方。

## VERA20K 中的归属

- `rules::phobos_globals::PhobosGlobals::berzerk_targeting`，通过 `phobos_shields::read_affected_house` 从 `[CombatDamage]` 读取。
- `sim::combat::fire_error::FireFacts::berzerk_targeting` 与 `FireQuery::can_target_berzerk_house`：在原版非法目标检查之后询问目标所属方是否被允许，不允许时返回 `Illegal`。
- `sim::combat::fire_error_world` 把全局值放在 `FirerPart` 上，并通过 `sim::combat::can_target_house` 使用发射者和目标的所属方、所属方表和联盟图作答。
- 当 Phobos 开启且取值不是 `all` 时，该值以 `phobos-berzerk-targeting-v1` 进入规则摘要。

## 原生证据

`Ext/Techno/Hooks.Firing.cpp:370-371` 的 `pTargetTechno` 分支：

```cpp
if (pThis->Berzerk && !EnumFunctions::CanTargetHouse(
        RulesExt::Global()->BerzerkTargeting, pThis->Owner, pTargetTechno->Owner))
    return CannotFire;
```
