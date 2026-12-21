---
layout: default
title: "围墙链式伤害"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 围墙链式伤害

围墙被打到倒数第二个受损阶段时，原版会把固定的 200 点伤害传给与它相连的四格围墙。Phobos 把这个数值变成规则，模组因此可以让链式伤害比围墙本身承受的伤害更高或更低。

```ini
[CombatDamage]
AdjacentWallDamage=200          ; 整数，默认 200
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[CombatDamage] AdjacentWallDamage` | `200` | 围墙进入倒数第二个受损阶段时传给每个相连邻格的伤害 |

`0` 表示围墙不再伤害邻格，`200` 即原版行为；取值不大于邻格的 `Strength` 时，仍要通过邻格自己的伤害判定，所以较小的值很少真正生效。

## 被替换的路径

`CellClass::DestroyOverlay @ 0x00480CB0` 写入围墙的下一受损阶段，并在倒数第二个阶段（`DamageLevels - 1`，且只有 `DamageLevels` 大于 2 时）于 `0x00480E31..0x00480EAE` 遍历四个正方向的格子。处于未受损阶段、且覆盖物类型相同的邻格会收到 `0x00480EA8` 处压栈的常量——字面值 `200`。Phobos 的 `CellClass_DestroyOverlay_AdjacentWallDamage` 钩子替换这条压栈，在 `0x00480EB4` 继续执行，并传入 `RulesExt::Global()->AdjacentWallDamage`（`Ext/Cell/Hooks.cpp:5`）。邻格自己的 `Strength`、随机判定和摧毁流程仍走原版。

链式伤害只走四个正方向、只对同一覆盖物类型生效，并且在围墙自身的摧毁判定之前执行，所以本次受击就被摧毁的围墙依然会先伤害邻格，与原版一致。

## VERA20K 的实现位置

- `rules/combat_damage.rs`：字段本身，用 Phobos 读取器从 `[CombatDamage]` 读取，因此该键存在时会为当前场景开启 Phobos。
- `rules/ruleset/lookup.rs`：`RuleSet::adjacent_wall_damage()` 在 Phobos 关闭时始终返回原版的 200，保证零售数据按原版运行。
- `sim/overlay_grid.rs`：`damage_wall_recursive` 的正方向遍历把该值作为参数接收，不再使用原版常量。
- `sim/combat/combat_aoe.rs`、`sim/world/sim_combat_commit.rs` 与 `sim/world/sim_navigation_rebuild.rs`：三处生产调用点。

Phobos 开启时该值进入联机规则摘要，因此玩家取值不一致的房间会被拒绝开始，而不是带着分歧开局。

## 行为说明

- 链式伤害仍受围墙自身的 `DamageLevels` 限制。`DamageLevels` 不大于 2 的围墙永远到不了倒数第二个阶段，因此无论该值多大都不会触发链式伤害；这是原版的判断。
- 邻格的帧号与连通性由原版的清理流程重算，与本键无关。
- 围墙因邻格被毁而消失后，强制攻击它的单位会脱离目标，这与 [修复原版游戏 Bug](original-bug-fixes.md) 中的修复相同，开启 Phobos 时同样生效；本键只改变存活邻格承受的伤害。