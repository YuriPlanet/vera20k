---
layout: default
title: "超级武器技术门"
lang: zh-CN
---

# 超级武器技术门 <a id="superweapon-techno-gates"></a>

[English](../phobos-superweapon-technos.md) · **简体中文** · [Deutsch](../de/phobos-superweapon-technos.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Phobos 为每个 `[SuperWeaponTypes]` 条目添加了三个可用性键。他们决定一个房子是否可能拥有超级武器——侧边栏授予、冲锋、命令和人工智能自己的使用——而不是它一旦发射就会产生什么效果。

```ini
[SOMESW]                    ; SuperWeaponType
SW.TechLevel=0              ; integer
SW.AuxTechnos=              ; List of TechnoTypes
SW.NegTechnos=              ; List of TechnoTypes
```

- `SW.AuxTechnos` — 房子必须拥有至少一项列出的技术。空列表不添加门。
- `SW.NegTechnos` — 房子不得拥有任何列出的技术。
- `SW.TechLevel` — 房子的科技等级必须达到这个值。这是一个简单的最低限度； `-1`并不特别。使用 `SW.AllowPlayer`/`SW.AllowAI` 来限制 AI 玩家使用武器。

“拥有”是`HouseExt::CountOwnedPresentAndLimboed`：本地活跃计数加上Phobos的独立边缘计数。即使工厂产品已经有了所有者，但仅靠建造是不算数的。进入运输工具或要塞后，已放置的技术仍然有效。 Limbo 跟踪不包括`Insignificant` 和`DontScore`；活跃计数器保留自己的本地准入规则，因此当前的`Insignificant=yes` techno 可以计数。计数器通过捕获、UnInit 和保存/加载保留签名事件历史记录。

## 本土身份 <a id="native-identity"></a>

`SWTypeExt::IsAvailable` (`src/Ext/SWType/SWHelpers.cpp`) 是整个链，按以下顺序：

```
TechLevel → Shots → AllowPlayer/AllowAI → RequiredHouses/ForbiddenHouses
→ AuxBuilding → Aux/NegBuildings → Aux/NegTechnos
```

Phobos将其安装在Ares的`SuperWeaponTypeClass::IsAvailable` (`src/Misc/Hooks.Ares.cpp`) 上方，因此Ares之门保持在原位，而Phobos的大门将其包裹起来。技术向量是`ValueableVector<TechnoTypeClass*>`：每个令牌在每个技术系列中解析（`TechnoTypeClass::Find`），跳过未知名称，到达的列表替换保留的列表，并且不存在的密钥保留它。列出的建筑大门——零售`AuxBuilding=`和Ares`SW.AuxBuildings`/`SW.NegBuildings`——仍由其现有所有者保留。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/native_processing.rs` 读取与 Ares 键相同的有序每次传递主体中的三个键，因此稍后命名超级武器的 INI 层会再次替换其列表，并在键不存在时保持级别。
- `rules/ruleset.rs` 每个注册定义投影一个 `PhobosSuperWeaponAvailability`，在 `phobos-super-availability-v1` 下进行散列 — 该投影涵盖了效果体 VERA20K 尚未实现的类型。
- `sim/superweapon/mod.rs::super_weapon_available` 是单个消费者。它首先应用技术级别测试，最后应用技术列表，围绕股票（或Ares）大门，并且授予通行证和人工智能共享它。
- `sim/house_tracking/phobos.rs` 拥有 Limbo 计数器和放置历史记录。生命周期的 Unlimbo、Limbo、capture 和 UnInit 挂钩更新它们；地图加载种子现有的不稳定脚对象后作者读者。计数器和放置历史记录都会被保存并进行哈希处理。

不具备此功能的构建不会读取任何密钥并保留库存 `AuxBuilding` 门。
