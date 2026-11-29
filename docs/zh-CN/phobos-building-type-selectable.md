---
layout: default
title: "为建筑物选择可选的Phobos类型"
lang: zh-CN
---

# 为建筑物选择可选的Phobos类型 <a id="optional-phobos-type-select-for-buildings"></a>

[English](../phobos-building-type-selectable.md) · **简体中文** · [Deutsch](../de/phobos-building-type-selectable.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 构建，让类型选择零售 ID 匹配拒绝的建筑物，在游戏中读取Ares方式 ([Ares](ares.md))，作为运送 `ares.mix` 的选定模组。

```ini
[General]                       ; rulesmd.ini
BuildingTypeSelectable=false    ; boolean, default no
```

打开开关后，在选定建筑物的情况下，第二次按 T（或侧边栏的“类型选择”按钮）将选择本地玩家拥有的该类型的每个建筑物，首先在屏幕上显示，当屏幕上没有更多建筑物时，在地图上进行选择。

## 本机站点 <a id="native-site"></a>

当 CanBeSelectedNow 虚拟 (vt+0x13C) 回答 true 时，或者对于建筑物，当其类型具有 `UndeploysInto=` (`0x00732C61..0x00732C83`) 时，类型选择的 ID 匹配 (`0x00732C30`) 接纳列出类型的对象。建筑物的 CanBeSelectedNow (`0x00459C00`) 首先询问 `0x00465D40`，仅对于具有 `UndeploysInto=` 的 1x1 类型（Phobos 将其命名为 `Is1x1AndUndeployable`），该答案才为 true，然后 TechnoClass 在 `0x006FC030` 处进行检查。两只分支都需要`UndeploysInto=`，因此未经修改的游戏类型仅选择取消部署的建筑物，例如建筑场； `GAPOWR` 从来都不是种子。

Phobos 在 `0x00465D40` 处的 `BuildingClass_Is1x1AndUndeployable_BuildingMassSelectable` 挂钩使其在 ID 匹配运行且设置了 `[General] BuildingTypeSelectable` 时回答 true，因此 CanBeSelectedNow 承认通过其 TechnoClass 检查的每个建筑物。当 Ares 未加载时 (`AresHelper::CanUseAres`)，挂钩会立即返回，因为两者都修补同一区域，因此 VERA 仅在 `phobos` 构建中读取开关，而游戏则以 Ares 方式读取，其中将加载 Ares.dll。

香草的工作方法 - 按住第二个T键并单击建筑物 - 永远不会运行ID匹配，这就是为什么它已经到达建筑物；点击和侧边栏按钮都运行`UICommands_TypeSelect`，这是钩子修补的路径。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` - `GeneralRules::building_type_selectable` 和`RuleSet::structure_type_selectable`，准入谓词：零售`UndeploysInto=` 测试，或每座打开开关的建筑物。
- `app/input/entity_pick.rs` - `type_select_candidates` 向谓词询问结构，而不是硬编码的`UndeploysInto` 测试。点击的调用者（T 键和侧边栏的 TypeSelect 按钮）和地图范围的舞台都经过它。

## 残差 <a id="residuals"></a>

- 打开开关后，本机 CanBeSelectedNow 仍将其 TechnoClass 检查 (`0x006FC030`) 应用于每个建筑物； VERA 认可该类型的所有建筑。触发因素：建筑物在开关打开时拒绝检查；作用：加入类型选择；罕见，仅供演示。
- 按住 T 键的单击和按住 T 键的带拖动根本不需要询问谓词即可到达建筑物，并且此键不会改变这一点。他们的入场是普通类型的组，所以开关只显示在水龙头和侧边栏按钮上。
