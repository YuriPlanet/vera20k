---
layout: default
title: "可选的 Phobos 建筑类型选择"
lang: zh-CN
---

# 可选的 Phobos 建筑类型选择

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这个 Phobos 功能在每个构建中都包含。设置 `[General] BuildingTypeSelectable=yes` 后，在 Phobos 与 Ares 都运行的游戏里（[Ares](ares.md)，例如选中了附带 `ares.mix` 的 mod），类型选择就能选中原版 ID 匹配所拒绝的建筑。VERA 在每个构建中读取这个键，但只有两个开关都打开时才让它生效。

```ini
[General]                       ; rulesmd.ini
BuildingTypeSelectable=false    ; 布尔值，默认 no
```

开关打开后，选中一座建筑再按第二次 T（或点侧边栏的“类型选择”按钮），就会选中本地玩家拥有的该类型的所有建筑：先选屏幕内的，屏幕内选完再扩到全图。

## 原生实现

类型选择的 ID 匹配（`0x00732C30`）接纳列出类型的对象，条件是它的 CanBeSelectedNow 虚函数（vt+0x13C）回答 true；对建筑而言，还包括其类型带 `UndeploysInto=` 的情况（`0x00732C61..0x00732C83`）。建筑的 CanBeSelectedNow（`0x00459C00`）先问 `0x00465D40`，后者只对带 `UndeploysInto=` 的 1x1 类型回答 true（Phobos 把它命名为 `Is1x1AndUndeployable`），随后再做 `0x006FC030` 处的 TechnoClass 检查。两条分支都要求 `UndeploysInto=`，所以未改动的游戏只能类型选中可展开的建筑，比如建造场；`GAPOWR` 永远不会成为选择起点。

Phobos 在 `0x00465D40` 的 `BuildingClass_Is1x1AndUndeployable_BuildingMassSelectable` 钩子，让它在 ID 匹配运行且 `[General] BuildingTypeSelectable` 已设置时回答 true，于是 CanBeSelectedNow 会接纳每个通过 TechnoClass 检查的建筑。Ares 未加载时（`AresHelper::CanUseAres`），该钩子立即返回，因为两者修补的是同一段区域；所以 VERA 在每个构建中都读取这个键，并且只在 Phobos 与 Ares 都运行时才让它生效。

原版里那个可用的做法——按住第二次 T 点击或框选拖拽建筑——根本不走 ID 匹配，这也是它本来就能选中建筑的原因；而轻点和侧边栏按钮都会执行 `UICommands_TypeSelect`，那才是钩子修补的路径。

## VERA20K 的归属

- `rules/ruleset/general.rs` —— `GeneralRules::building_type_selectable`，即 Phobos 键及其默认值。
- `rules/ruleset/country_side.rs` —— `RuleSet::building_type_select_admission`，建筑类型准入：RA2 的纯 ID 匹配或 YR 的 `UndeploysInto=` 独立分支无条件放行；`CanBeSelectedNow` 的类型门（Phobos 开关、Ares `MassSelectable=`、`ConsideredVehicle=` 与 `PerFactoryQueues=yes`）仍要求实例通过它的 TechnoClass 检查。
- `app/input/entity_pick.rs` —— `type_select_candidates` 对建筑询问该准入，并对 `CanBeSelectedNow` 分支执行 `selection_techno_prefix`（`0x006FC030` 的 TechnoClass 检查）。轻点的两个调用方（T 键与侧边栏的 TypeSelect 按钮）以及全图阶段都经过它。
