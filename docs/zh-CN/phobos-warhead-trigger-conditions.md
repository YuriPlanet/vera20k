---
layout: default
title: "弹头生效条件"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 弹头生效条件

这五个 `[Warhead]` 键限制 Phobos 弹头在哪些目标上起爆、其直接伤害可以作用于哪些目标，以及 Phobos 引入的效果是否要求目标护甲的 `Verses` 非零。所有构建都会读取这些键，并通过 Phobos 开关启用；使用原版数据时，默认值保持原版玩法不变。

```ini
[YOURWARHEAD]                  ; [Warheads] 中的条目
AffectsBelowPercent=1.0        ; 浮点数或百分比，默认 1.0
AffectsAbovePercent=0.0        ; 浮点数或百分比，默认 0.0
AffectsVeterancy=all           ; 枚举列表 none|rookie|veteran|elite|all，默认 all
AffectsNeutral=yes             ; 布尔值，默认 yes
EffectsRequireVerses=yes       ; 布尔值，默认 yes
```

实际键名是带复数 `Affects` 的 `AffectsBelowPercent` 和 `AffectsAbovePercent`。Phobos 只对 `Crit.AffectBelowPercent`/`Crit.AffectAbovePercent` 兼容旧的单数 `Affect...` 拼写；Warhead 本体键名没有旧拼写别名。

## 键与目标规则

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `AffectsBelowPercent` | `1.0` | 目标生命值必须不超过其类型的 `Strength` 比例（`<=`） |
| `AffectsAbovePercent` | `0.0` | 目标生命值必须高于该比例（正生命值用 `>`；非正生命值用 `>=`） |
| `AffectsVeterancy` | `all` | 逗号分隔的等级列表（`none`、`rookie`、`veteran`、`elite`、`all`）；仅匹配列出的等级 |
| `AffectsNeutral` | `yes` | 设为 `no` 时拒绝所属方为中立的目标（`MultiplayPassive=` / `HouseClass::IsNeutral`） |
| `EffectsRequireVerses` | `yes` | 为 `yes` 时 Phobos 效果要求目标护甲的 `Verses` 非零；为 `no` 时跳过该检查 |

`AffectsBelowPercent` 和 `AffectsAbovePercent` 接受小数或百分比（`0.5` 与 `50%` 等价），由 Phobos 的 double 读取器解析。两个条件必须同时满足；若 above 大于 below，弹头永远不会匹配（Phobos 只输出开发者警告）。`HealthCheck` 由 `AffectsAbovePercent > 0.0 || AffectsBelowPercent < 1.0` 派生。

生命值比例使用目标 TechnoType 的 `Health / Strength`（步兵、载具、飞行器和建筑都适用）。正生命值时判定为 `health > above && health <= below`；零或负生命值时为 `health >= above && health <= below`，但生命值非正且 `Strength` 为零时直接通过。正生命值而 `Strength` 为零时按原版无穷大处理，不满足上界。

`AffectsVeterancy` 使用 Phobos 的 `AffectedVeterancy` 位掩码。枚举不区分大小写，可用逗号组合（如 `veteran,elite`），会忽略 token 周围的空格和制表符。只要有一个未知 token，整次读取就失败并保留调用方当前值（默认是 `all`）。`all` 匹配所有目标；否则 elite、veteran 分别匹配对应位，rookie（包括建筑以及没有独立等级的类型）匹配 `rookie` 位，因此 `none` 不匹配任何目标。

`AffectsNeutral=no` 会在盟友/敌人判定之前拒绝中立目标；非中立所属方不受此键影响。中立检查同时位于 Phobos 的 `WarheadTypeExt::CanTargetHouse`（`src/Ext/WarheadType/Body.cpp`）和直接伤害入口中，即使伤害调用设置了 `IgnoreDefenses` 也仍然生效。

`EffectsRequireVerses` 控制 Phobos 的逐目标效果（`DetonateOnOneUnit`：暴击、AttachEffect、护盾修正及其他 Phobos 弹头效果）。为 `yes` 时，目标还必须通过 `AffectsAir`/`AffectsGround` 与 `GetWarheadVersusArmor(...) != 0.0`；当目标拥有活跃且未被穿透的护盾时，后者使用护盾的护甲类型。为 `no` 时跳过这些检查，Phobos 效果仍会执行。它不控制原版伤害、原版 `AnimList`，也不控制辐射等非 `DetonateOnOneUnit` 路径。默认值请以 Phobos 构造函数为准（`src/Ext/WarheadType/Body.h` 中的 `WarheadTypeExt`）：`EffectsRequireVerses` 初始化为 `true`，尽管 Phobos 文档示例写的是 `false`。

## Phobos hook 与 VERA20K 归属

- **子弹门控：** `BulletClass_Logics_NewChecks @ 0x4690D4`（`src/Ext/Bullet/Hooks.DetonateLogics.cpp`），由子弹类型的 `Shrapnel.ObeyWarheadTriggerConditions` 控制（覆盖 `[CombatDamage]` 全局值，默认 `yes`）。不满足条件的 Techno 目标会跳过震动抽取和弹头主体，转入冲击 extras（`0x469AA4`）。VERA20K 在 `sim::combat::world_receiver::warhead_trigger_skips` 实现。
- **逐目标 Phobos 阶段：** `WarheadTypeExt::Detonate` 与 `DetonateOnOneUnit`（`src/Ext/WarheadType/Detonate.cpp`）对每个受影响目标调用 `CanTargetHouse` 和 `CanAffectTarget`，不只特殊冲击如此。VERA20K 在 `crit::can_detonate_on` 中对普通 `CellSpread` 目标同样应用 `shield::can_target_house`、`warhead_triggers_allow` 和 `crit::can_affect_target`。
- **直接 ReceiveDamage 门控：** Phobos `TechnoClass_ReceiveDamage_Shield`（`0x701900`，`src/Ext/Techno/Hooks.ReceiveDamage.cpp`）。在护盾阶段、伤害倍率和 Phobos 效果之前，依次检查 `IsHealthInThreshold`、`IsVeterancyInThreshold`、`AffectsNeutral` 和 invoker 条件；失败时把 `damage` 设为 0 并从 hook 返回，原函数以 0 继续。VERA20K 在 `world_receiver::commit_entity` 中执行相同门控；被拒绝的调用会跳过 Phobos 护盾和护甲倍率阶段。普通防御路径上原版低伤害下限会把 0 提升为 1 点；若调用设置了 `IgnoreDefenses`，该下限不执行，伤害为 0。

## 限制

- `ApplyPerTargetEffectsOnDetonate=no` 仍是 VERA20K 的残余差异：Phobos 会在 `ReceiveDamage` 中运行逐目标阶段，VERA20K 则在起爆时对同一批目标运行，使用相同的逐目标随机数。
- 本分支尚未移植同样会读取所属方筛选的 Phobos `WarheadTypeExt::CanKill` 路径。
- `Shrapnel.ObeyWarheadTriggerConditions` 详见[空爆、分裂与碎片](phobos-airburst-splits.md)，其触发检查只检查 health、veterancy、neutral 和 invoker 四项，不含 `EffectsRequireVerses`（后者只在 `CanAffectTarget` / `DetonateOnOneUnit` 中检查）。

另见[弹头动画](phobos-warhead-animation.md)与[护盾](phobos-shields.md)。