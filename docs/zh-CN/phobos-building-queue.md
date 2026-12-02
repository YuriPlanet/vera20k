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

开关打开后，按下某个 BuildingType 的建造图标会把该建筑追加到该分类工厂正在生产或已完成的产品之后，而不是丢弃它或替换在制建筑。排队建筑的建造只在当前已完成建筑放置之后才开始。若启用了 `[VERA] ShiftQueue=`，VERA 现有的 Shift 点击批量队列也可能追加多份建筑副本。

来源：`0x4FA520` 跳过 `HouseClass_BeginProduction` 的忙碌拒绝，`0x4C9C7B` 跳过 `FactoryClass_QueueProduction` 的在制产品放弃，`0x6AB689` 跳过 `SelectClass::Action` 的建筑忙碌检查（`src/Ext/Building/Hooks.cpp`）。

## VERA20K 的归属

- `rules/ruleset.rs` —— `[General]` 读取及其配置哈希。
- `rules/personal_rules.rs` —— 组合进场景根的选项复选框。
- `app/persistence/options_profile.rs` —— `[VERA]` 读写与默认值。
- `ui/main_menu_dialogs/options.rs` —— 选项复选框及其事件。
- `sim/production/factory_lifecycle.rs` —— `enqueue_selected` 绕开忙碌拒绝与在制产品放弃；现有的通用队列尾部本就会在放置后开始下一座建筑。
- `app/input/sidebar_eva.rs` —— 建筑忙碌条带接受按下，开关打开时 Shift 重复还能追加。
- `app/input/dispatch.rs` —— 把规则开关传给点击决策。
- `app/presentation/sidebar_build.rs` —— 在 `phobos` 特性或规则开关下显示建筑/防御的队列计数徽章。
- `sim/production/factory.rs` —— `cancel_one` 遵循 Phobos 的 `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8`，它以 `BuildCat == DontCare` 测试取代原版做法，因此取消建筑会先删除排队副本，再动在制产品。该改写在不 Phobos 时是无条件的，规则开关也会在默认构建中启用它：`cancel_one` 只要满足 `phobos` 特性或 `[General] BuildingProductionQueue=` 就照此执行。正因如此，Shift + 右键 ABANDON_ALL 会排空所点类型的每一份排队副本（同时打开 `Shift-Click Batch Queue` 时），而不是只放弃在制建筑。

## 残留

- 电脑的基地规划器仍是一次只请求一座建筑；该开关不增加新的 AI 规划或队列深度。
- 排队建筑的图标沿用现有的通用队列计数。徽章的工厂查找只在 Phobos 的 `StripClass_DrawStrip_FindFactoryDehardCode @ 0x006A9C54` 下解析建筑的工厂，而那是无条件的，所以 `shows_queue_badge` 会在 `phobos` 特性下、或规则开关打开时，为建筑/防御分类打开徽章。
- 该改写位于共享的 `House::Abandon_Production` 主体中，但在其他 `cancel_production_for_owner` 调用者里，只有工厂建筑的分离（`0x0044EE9E..0x0044EEC3`：`all = false` 配在制类型的索引）在 Phobos 构建中会变：若存在在制类型的排队副本，现在会删除该副本并保留在制产品。移动交付与 `refund_failed_delivery` 调用者没有 BuildCat，本来就走这条分支；`abandon_after_placement` 在 `complete_placement` 清空在制产品之后运行，所以 Phobos 自己的“在制为空则跳过”让那里保持原版行为。本页只有侧边栏右键路径有测试覆盖。
- 建筑取消的顺序来自对 `0x004FAAC4..0x004FAB2F` 的静态解码。`factory::tests` 现在会执行建筑 ABANDON_ALL 的“先排空、后放弃”序列（`cancel_all_structures_drain_the_queue_then_the_held_product` 与 `building_queue_option_drains_copies_in_a_default_build`），所以它不再只有指令层面的依据。
- 建筑的 Shift 点击批量是 VERA 的便利功能，不是原生行为；它仍受 `[VERA] ShiftQueue=` 与 `[General] MaximumQueuedObjects=` 约束。

## 设计立场

建筑生产队列源自 Phobos，但 VERA20K 把它提升为**每个**构建都可用的第一方玩家选项——没有编译开关，也不依赖 Phobos 规则集。它改变生产的玩法，因此以场景规则的形式进入模拟，所有对端、存档与录像读到的都一致，而不是某个客户端自己的偏好。它切实改善了游玩体验。联机房间采用房主的选择，与地形变形一样。这也延续了 VERA 的先例：Shift 点击批量队列从 Ares 引入后，同样被提升为常规、始终可用的便利功能。
