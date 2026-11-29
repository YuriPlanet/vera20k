---
layout: default
title: "构建生产队列"
lang: zh-CN
---

# 构建生产队列 <a id="building-production-queue"></a>

[English](../phobos-building-queue.md) · **简体中文** · [Deutsch](../de/phobos-building-queue.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


每个构建都会读取 Phobos 的规则密钥； mod、模式或地图可以设置它。默认为`no`。

```ini
[General]
BuildingProductionQueue=no ; boolean
```

玩家可以通过“选项”中的“**游戏玩法→构建生产队列**”（`VERA.INI` 中的`[VERA] BuildingProductionQueue=yes`）将其打开。该框是一个规则开关，因为地形变形是（`rules/personal_rules.rs`）：下一个离线场景的根得到`[General] BuildingProductionQueue=yes`，因此模拟、保存、回放和规则散列都读取相同的值，并且匹配保持其开始的值。网络房间改为玩主机的盒子（`HostRules`、[room rules](Networking.md#room-rules)），主机也可以在房间的游戏选项中勾选；启动器的网络匹配 (`tools/spawn`) 没有主机，无需主机即可进行游戏。密钥是在 `phobos_read` 外部读取的，因此盒子不会打开 Phobos 的其余部分。

打开开关后，BuildingType 浮雕压机会附加到类别工厂正在运行或已完成的产品后面，而不是被丢弃或替换所持有的建筑物。排队建筑物的建造仅在当前已完成的建筑物放置后开始。当启用 `[VERA] ShiftQueue=` 时，VERA 现有的 Shift-Click 批处理队列也可能会附加多个构建副本。

来源：`0x4FA520` 跳过`HouseClass_BeginProduction` 繁忙拒绝，`0x4C9C7B` 跳过`FactoryClass_QueueProduction` 的持有产品放弃，`0x6AB689` (`src/Ext/Building/Hooks.cpp`) 跳过`SelectClass::Action` 繁忙结构检查。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — `[General]` 读取及其配置哈希。
- `rules/personal_rules.rs` — 组成场景根的选项框。
- `app/persistence/options_profile.rs` — `[VERA]` 读/写和默认值。
- `ui/main_menu_dialogs/options.rs` — 选项复选框及其事件。
- `sim/production/factory_lifecycle.rs` — `enqueue_selected` 阻止繁忙的拒绝和持有产品的放弃；现有的通用队列尾部已经在放置后开始下一个构建。
- `app/input/sidebar_eva.rs` — 繁忙的结构条接受按下，并且当开关打开时可以附加 Shift 重复。
- `app/input/dispatch.rs` — 将规则切换传递给点击决策。
- `app/presentation/sidebar_build.rs` — 在`phobos` 功能或规则开关下打开建筑/防御队列计数徽章。
- `sim/production/factory.rs` — `cancel_one` 遵循 Phobos 的 `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8`，它取代了普通的 `BuildCat == DontCare` 测试，因此结构取消会删除保留产品之前的排队副本。在 Phobos 中重写是无条件的，并且规则开关也在默认构建中启用它：`cancel_one` 遵循 `phobos` 功能或 `[General] BuildingProductionQueue=`。这就是为什么 Shift + 右键单击​​ ABANDON_ALL 会耗尽所单击类型的每个排队副本（`Shift-Click Batch Queue` 也打开），而不是仅放弃保留的建筑物。

## 残差 <a id="residuals"></a>

- 计算机的基本规划器仍然一次请求一栋建筑；交换机不会添加新的 AI 规划或队列深度。
- 排队建筑客串使用现有的通用队列计数。徽章的工厂查找仅在 Phobos 的 `StripClass_DrawStrip_FindFactoryDehardCode @ 0x006A9C54` 下解析结构的工厂，这是无条件的，因此 `shows_queue_badge` 在 `phobos` 功能下或每当规则开关打开时打开建筑/防御类别。
- 重写位于共享的 `House::Abandon_Production` 主体中，但对于其他 `cancel_production_for_owner` 调用者，只有工厂建筑物的分离（`0x0044EE9E..0x0044EEC3`：`all = false` 与保留类型的索引）在 Phobos 构建中发生更改：如果存在保留类型的排队副本，它现在会删除该副本并保留保留的产品。移动交付和 `refund_failed_delivery` 呼叫者没有 BuildCat 并且已经占据了这个手臂，并且 `abandon_after_placement` 在 `complete_placement` 清除了持有的产品之后运行，因此 Phobos 自己的空持有跳跃将香草保留在那里。这里只测试侧边栏右键路径。
- 结构取消命令来自`0x004FAAC4..0x004FAB2F`的静态解码。 `factory::tests` 现在执行结构 ABANDON_ALL 先漏后放弃序列（`cancel_all_structures_drain_the_queue_then_the_held_product` 和 `building_queue_option_drains_copies_in_a_default_build`），因此它不再仅受指令支持。
- 按住 Shift 键并单击对建筑物进行批处理是 VERA 的便利，而不是本机行为；它仍然受`[VERA] ShiftQueue=` 和`[General] MaximumQueuedObjects=` 管辖。

## 设计立场 / 设计立场 <a id="design-stance-设计立场"></a>

建筑生产队列起源于 Phobos，但 VERA20K 将其提升为**每个**构建中可用的第一方播放器选项 - 没有功能标志，也不依赖于 Phobos 规则集。它改变了制作的方式，因此它可以将模拟作为每个同行、保存和回放读取的场景的规则，而不是作为某个客户的偏好。它极大地改善了游戏体验。网络房间播放主机的选择，就像播放主机的地形变形一样。这遵循了 VERA 的 Shift-Click 批处理队列的先例，该队列是从 Ares 中采用的，并且同样升级为正常的、始终可用的便利。

生产建筑线虽然继承了Phobos，但我们把它转正为所有构建都可用的一方玩家功能：不依赖Phobos编译开关，也不依赖Phobos规则集。它会改变生产的玩法，所以以场景规则的形式进入模拟，所有玩家、文件和录像到的都一样，而不是某些客户端自己的偏好。它能显着改善玩家体验。连接房间使用房主的设置，与变形一样。这与VERA从Ares引入Shift-Click 批量队列、并将其转变成普通可用功能的先例一致。
