---
layout: default
title: "建筑生产队列"
lang: zh-CN
---

# 建筑生产队列

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

每个构建都会读取 Phobos 的这条规则键；mod、模式或地图可以设置它。默认值为 `no`。

```ini
[General]
BuildingProductionQueue=no ; 布尔
```

玩家可在选项的“**游戏玩法 → 建筑生产队列**”中打开它（`VERA.INI` 里的 `[VERA] BuildingProductionQueue=yes`）。这个复选框是一项规则开关，与地形变形相同（`rules/personal_rules.rs`）：下一个离线场景的根会带上 `[General] BuildingProductionQueue=yes`，于是模拟、存档、录像与规则哈希读到同一个值，一局对战也保持开局时的设定。联机房间改用房主的设置（`HostRules`，[房间规则](Networking.md#room-rules)），房主也能在房间的游戏选项里勾选；启动器的联机对战（`tools/spawn`）没有房主，按不带该开关运行。该键在 `phobos_read` 之外读取，所以这个复选框不会把 Phobos 的其余部分一并打开。

开关打开后，按下某个 BuildingType 的建造图标会把该建筑追加到该分类工厂正在生产或已完成的产品之后，而不是丢弃它或替换在制建筑。排队建筑的建造只在当前已完成建筑放置之后才开始。若启用了 `[VERA] ShiftQueue=`，VERA 现有的 Shift 点击批量队列也可能追加多份建筑副本。不使用玩家规则的电脑基地规划器同样会保留一小段后续建筑队列，因此这个开关既改变人类侧边栏，也改变电脑的建造节奏。

来源：`0x4FA520` 跳过 `HouseClass_BeginProduction` 的忙碌拒绝，`0x4C9C7B` 跳过 `FactoryClass_QueueProduction` 的在制产品放弃，`0x6AB689` 跳过 `SelectClass::Action` 的建筑忙碌检查（`src/Ext/Building/Hooks.cpp`）。

## VERA20K 的归属

- `rules/ruleset.rs` —— `[General]` 读取及其配置哈希。
- `rules/personal_rules.rs` —— 组合进场景根的选项复选框。
- `app/persistence/options_profile.rs` —— `[VERA]` 读写与默认值。
- `ui/main_menu_dialogs/options.rs` —— 选项复选框及其事件。
- `sim/production/factory_lifecycle.rs` —— `enqueue_selected` 绕开忙碌拒绝与在制产品放弃；现有的通用队列尾部本就会在放置后开始下一座建筑。
- `sim/snapshot/migration.rs` —— 当前存档布局标识，以及所有旧存档转换时补上的空 AI 队列。
- `sim/ai_base_building.rs` —— `HouseAiProduction` 在当前选择之后最多保留四个计划建筑类型，`choose_building` 只在开关打开时填充该尾部。当前建筑离开建造场时，`advance_building_choice` 会把下一类型提上来；被放弃的电脑建筑也走同一步。该队列属于房屋状态，因此存档与哈希都能读到。
- `sim/production/factory_ai.rs` —— 电脑建筑开工被拒绝时消费队首，而不是清空整个尾部；开关关闭时仍是原版清空。
- `app/input/sidebar_eva.rs` —— 建筑忙碌条带接受按下，开关打开时 Shift 重复还能追加。
- `app/input/dispatch.rs` —— 把规则开关传给点击决策。
- `app/presentation/sidebar_build.rs` —— 在运行时 Phobos 开关或规则开关打开时显示建筑/防御的队列计数徽章。Phobos 游戏中的徽章查找是无条件的，所以只打开队列的默认游戏也读到同一个建筑工厂查找。
- `sim/production/factory.rs` —— `cancel_one` 遵循 Phobos 的 `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8`：它取代原版对 `BuildCat == DontCare` 的测试，因此取消建筑会先删除排队副本，再动在制产品。该改写在不带 Phobos 的游戏里也有条件地由规则开关启用：调用方把 `rules.phobos()` 与 `[General] BuildingProductionQueue=` 合并后传下去。正因如此，Shift + 右键 ABANDON_ALL 会排空所点类型的每一份排队副本（同时打开 `Shift-Click Batch Queue` 时），而不是只放弃在制建筑。

## 限制

- 电脑尾部刻意只放四个计划建筑类型，而不是节点身份：只要还有任一未填计划节点需要该类型，类型就保留，因此同类型的两个节点共用一个尾部槽位。它不会新造计划节点、跳过前置条件或提高 `MaximumQueuedObjects`；放不下的节点仍通过普通工厂路径失败。
- 排队建筑的图标沿用现有的通用队列计数。
- 带非零 BuildCat 的单次建筑取消会删除一份排队副本并保留在制产品。共享的 `Abandon_Production` 主体已通过 `cancel_production_for_owner` 对一个排队建筑做过测试；其他调用方保持原生选择器（移动交付与失败交付退款没有 BuildCat，放置后放弃没有在制产品并走“在制为空则跳过”）。
- 建筑的 Shift 点击批量是 VERA 的便利功能，不是原生行为；它仍受 `[VERA] ShiftQueue=` 与 `[General] MaximumQueuedObjects=` 约束。

## 设计立场

建筑生产队列源自 Phobos，但 VERA20K 把它提升为**每个**构建都可用的第一方玩家选项——没有编译开关，也不依赖 Phobos 规则集。它改变生产的玩法，因此以场景规则的形式进入模拟，所有对端、存档与录像读到的都一致，而不是某个客户端自己的偏好。它切实改善了游玩体验。联机房间采用房主的选择，与地形变形一样。这也延续了 VERA 的先例：Shift 点击批量队列从 Ares 引入后，同样被提升为常规、始终可用的便利功能。
