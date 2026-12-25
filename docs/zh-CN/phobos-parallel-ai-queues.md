---
layout: default
title: "可选的 Phobos 分类 AI 克隆限制"
lang: zh-CN
---

# 可选的 Phobos 分类 AI 克隆限制

这些键让遭遇战中的电脑阵营并行克隆生产，只排除你指定的类别或科技对象。它们在每个构建中都生效：在规则、模式或地图里将 `ForbidParallelAIQueues` 键设为开启（`=yes`），就会为整局打开 Phobos（见 [Phobos 开关](phobos.md#the-phobos-switch)），而设为 `=no`（原版默认值）则不会打开 Phobos；没有 Phobos 时这些都不运行。Ares 也会读的 `AllowParallelAIQueues` 本身并不能打开它。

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

这些标签只在 `AllowParallelAIQueues` 不为 `no` 时起作用：Phobos 把这道门默认设为 yes，而 Ares 的文档把 `no` 当作停止 AI 克隆的开关。门开着时，某类别的第一座生产建筑占据该阵营的槽位。同一类别的第二座建筑，在该类别的 `ForbidParallelAIQueues.<Category>` 已设置，或该阵营当前对该类别的选择（`Producing*TypeIndex`）带有 `ForbidParallelAIQueues=yes` 时，不会开始自己的建造。单位、步兵或飞行器离开工厂，或放弃被禁止的类别/类型，都会释放槽位；移除持有槽位的建筑（出售、摧毁或取消部署，无论是否闲置）同样如此。已放置的建筑会一直占着这一槽位：出厂钩子（0x44531F）永远到不了，因为出厂流程在开头就把该阵营的建筑选择置为 -1（0x444F3F），钩子前的比较（0x44531B）随之失败。

来源：`RulesExt` 的读取在 `src/Ext/Rules/Body.cpp`，科技对象一侧在 `src/Ext/TechnoType/Body.cpp`，另有 `src/Ext/Building/Hooks.Production.cpp`（0x4401BB、0x4502F4、0x4CA07A、0x444119、0x444131、0x443CCA、0x44531F），以及 `src/Ext/House/Body.cpp` 的 `HouseExt::OnDetach`——建筑被移除时由 `AnnounceInvalidPointer` 钩子（0x7258D0，`src/Phobos.Ext.cpp`）调到。

## VERA20K 的归属

- `rules/phobos_parallel_ai_queues.rs` — `[GlobalControls]` 的读取与类别查询。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`）；`RuleSet::parallel_ai_queues_act` 把这一条件加到下面每个钩子的 Ares 门槛上。
- `rules/ruleset.rs` — 投影与配置哈希。
- `rules/object_type.rs` — 按类型的 `ForbidParallelAIQueues=`。
- `sim/ai_base_building.rs` — 按类别、按阵营的工厂槽位，Ares 在 `AllowParallelAIQueues=no` 下的串行队列也用它（[ares-building-house-hooks.md](ares-building-house-hooks.md)）；该门确保一局中只有一方生效。
- `sim/production/factory_ai.rs` — 起始门。
- `sim/production/production_queue.rs` — 单位/步兵/飞行器出厂前置中的释放，位于 FreeRadio 与放置重试之前。
- `sim/production/factory_lifecycle.rs` — 放弃时的释放。
- `sim/world/lifecycle/pointer_expiry.rs` — 指针失效广播中的移除释放。

## 残留

- 类型检查读取原生的 `Producing*TypeIndex` 选择字段。没有 NPSE 的构建对陆上与海军工厂沿用原版共享的单位选择，因此海军生产者的产品检查用的是那个共享槽。
- 飞行器在停机位满时重设主工厂的钩子（0x4401BB）处于休眠：VERA 在停机位满时没有 AI 主工厂切换。
