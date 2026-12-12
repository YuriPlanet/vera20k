---
layout: default
title: "超级武器科技门槛"
lang: zh-CN
support:
  - extension: Phobos
    state: not-ported
    optional: true
---

# 超级武器科技门槛

Phobos 为每个 `[SuperWeaponTypes]` 条目新增三个可用性键。它们决定一个阵营能否拥有该超级武器——侧边栏授予、充能、命令与 AI 的使用——而不影响它发射后的效果。

VERA20K 尚未移植这条链：代码仍在 `cfg(feature = "phobos")` 之后，而它不是 Cargo feature，因此没有任何构建会编译它。

```ini
[SOMESW]                    ; SuperWeaponType
SW.TechLevel=0              ; integer
SW.AuxTechnos=              ; List of TechnoTypes
SW.NegTechnos=              ; List of TechnoTypes
```

- `SW.AuxTechnos` — 阵营必须至少拥有一个所列科技对象；列表为空则不加门槛。
- `SW.NegTechnos` — 阵营不得拥有所列的任何科技对象。
- `SW.TechLevel` — 阵营的科技等级必须达到该值。它就是个最低值，`-1` 并不特殊。要把武器只留给 AI，请用 `SW.AllowPlayer`/`SW.AllowAI`。

“拥有”按 `HouseExt::CountOwnedPresentAndLimboed` 统计：原生活跃计数，加上 Phobos 另设的 Limbo 计数。仅仅建造不算，即便工厂产出物此时已有归属。已放置的科技对象进入运输载具或进驻建筑后仍然计入。Limbo 统计排除 `Insignificant` 与 `DontScore`；活跃计数器各自沿用原生的准入规则，因此一个在场的 `Insignificant=yes` 科技对象可以计入。计数器在占领、UnInit 与存读档过程中保留带符号的事件历史。

## 原生实现

`SWTypeExt::IsAvailable`（`src/Ext/SWType/SWHelpers.cpp`）就是整条链，顺序如下：

```
TechLevel → Shots → AllowPlayer/AllowAI → RequiredHouses/ForbiddenHouses
→ AuxBuilding → Aux/NegBuildings → Aux/NegTechnos
```

Phobos 将 Ares 的 `SWTypeExt::IsAvailable`（`src/Misc/Hooks.Ares.cpp`，Ares 基址 `+0x32BE0` 与 `+0x335E0`）补丁为调用自己的实现，因此 Ares 的门槛原位保留，Phobos 的门槛把它们包住。科技对象列表是 `ValueableVector<TechnoTypeClass*>`：每个词条在所有科技对象族中解析（`TechnoTypeClass::Find`），未知名字跳过；读到列表就替换原有列表，键缺失则保留原列表。上文提到的建筑门槛——原版 `AuxBuilding=` 与 Ares 的 `SW.AuxBuildings`/`SW.NegBuildings`——仍归各自的所有者。

## VERA20K 的归属

- `rules/native_processing.rs` 在与 Ares 键同一趟有序处理中读取这三个键：后一层 INI 再次提到该超级武器时替换其列表，键缺失时保留等级。
- `rules/ruleset.rs` 为每个已注册定义投影一个 `PhobosSuperWeaponAvailability`，以 `phobos-super-availability-v1` 参与哈希——投影覆盖效果体尚未在 VERA20K 实现的类型。
- `sim/superweapon/mod.rs::super_weapon_available` 是唯一的消费者：它先判 TechLevel、最后判科技对象列表，包在原版（或 Ares）门槛之外，授予流程与 AI 共用。
- `sim/house_tracking/phobos.rs` 拥有 Limbo 计数器与放置历史。生命周期的 Unlimbo、Limbo、占领与 UnInit 钩子更新它们；地图加载在作者读取器之后，为既有的 Limbo 步兵对象播种。计数器与放置历史都参与存档与哈希。

不具备该能力的构建不读取任何键，保留原版 `AuxBuilding` 门槛。
