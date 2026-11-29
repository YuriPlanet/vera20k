---
layout: default
title: "可选的 Phobos 每类别 AI 克隆限制"
lang: zh-CN
---

# 可选的 Phobos 每类别 AI 克隆限制 <a id="optional-phobos-per-category-ai-clone-limits"></a>

[English](../phobos-parallel-ai-queues.md) · **简体中文** · [Deutsch](../de/phobos-parallel-ai-queues.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


除了您排除的类别或技术类型之外，这些键可以让小冲突计算机室并行克隆生产。它们在每个构建中都有效：规则、模式或地图中的 `ForbidParallelAIQueues` 键可在游戏中打开 Phobos ([the Phobos switch](phobos.md#the-phobos-switch))，如果没有 Phobos，则所有这些都不会运行。 `AllowParallelAIQueues`，Ares也读，但不会打开它。

```ini
[GlobalControls]
AllowParallelAIQueues=yes          ; boolean, default yes
ForbidParallelAIQueues.Infantry=no ; boolean
ForbidParallelAIQueues.Vehicle=no  ; boolean
ForbidParallelAIQueues.Navy=no     ; boolean
ForbidParallelAIQueues.Aircraft=no ; boolean
ForbidParallelAIQueues.Building=no ; boolean

[SOMETECHNO]                       ; TechnoType
ForbidParallelAIQueues=false       ; boolean
```

除非 `AllowParallelAIQueues=no`，否则这些标签适用：Phobos 默认门为 yes，而 Ares 将 `no` 记录为停止 AI 克隆的开关。大门打开后，该类别的第一座工厂建筑占据了房屋的位置。当该类别的 `ForbidParallelAIQueues.<Category>` 设置时，或者当房屋当前对该类别的选择 (`Producing*TypeIndex`) 具有 `ForbidParallelAIQueues=yes` 时，同一类别的第二个建筑物不会启动自己的构建。离开工厂的部队、步兵或飞机，或放弃禁止的类别/类型，都会释放该插槽，拆除容纳该插槽的建筑物（出售、摧毁或取消部署、闲置或闲置）也是如此。放置的结构保留了建筑物槽位：建筑物出口的钩子（0x44531F）永远不会到达，因为出口在开始时将房屋的建筑物选择设置为-1（0x444F3F），然后在钩子（0x44531B）之前进行比较失败。

源：`RulesExt` 读入 `src/Ext/Rules/Body.cpp`，TechnoType 读入 `src/Ext/TechnoType/Body.cpp`、`src/Ext/Building/Hooks.Production.cpp` (0x4401BB、0x4502F4、0x4CA07A、0x444119、0x444131、0x443CCA、0x44531F) 和 `HouseExt::OnDetach` `src/Ext/House/Body.cpp`，`AnnounceInvalidPointer` 钩子（0x7258D0，`src/Phobos.Ext.cpp`）到达已移除的建筑物。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_parallel_ai_queues.rs` — `[GlobalControls]` 读取和类别查询。
- `rules/phobos_switch.rs` — Phobos是否演奏 (`RuleSet::phobos`)，`RuleSet::parallel_ai_queues_act` 会为下面的每个钩子添加到Ares的大门。
- `rules/ruleset.rs` — 投影和配置哈希。
- `rules/object_type.rs` — 每个类型`ForbidParallelAIQueues=`。
- `sim/ai_base_building.rs` — 每个类别的每个房屋工厂槽位，`AllowParallelAIQueues=no` 下的 Ares 串行队列也使用它 ([ares-building-house-hooks.md](ares-building-house-hooks.md))；大门只允许两人中的一个参与游戏。
- `sim/production/factory_ai.rs` — 起始门。
- `sim/production/production_queue.rs` — 在 FreeRadio 和放置重试之前，单位/步兵/飞机退出前奏发布。
- `sim/production/factory_lifecycle.rs` — 放弃版本。
- `sim/world/lifecycle/pointer_expiry.rs` — 指针到期广播中的删除释放。

## 残差 <a id="residuals"></a>

- 类型检查读取本机`Producing*TypeIndex` 选择字段。没有 NPSE 的构建会保留陆地和海军工厂的原版共享单位选择，因此海军生产商的产品检查使用该共享槽。
- 飞机自由坞主工厂重新分配挂钩 (0x4401BB) 处于休眠状态，因为 VERA 在完整坞站上没有 AI 主工厂开关。
