---
layout: default
title: "工厂限制与 MultipleFactory 加成"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 工厂限制与 MultipleFactory 加成

Phobos 允许一座建筑不参与 `[General] MultipleFactory=` 的建造加速，也允许工业工厂只对部分科技类型提供造价优惠，并限制同一种工厂建筑计入几次。

```ini
[BUILDING]                         ; BuildingType, rulesmd.ini
ExcludeFromMultipleFactoryBonus=false   ; 布尔值，默认 false

[PLANT]                            ; BuildingType, rulesmd.ini
FactoryPlant.AllowTypes=MTNK,Grizzly  ; 科技类型列表；空表示全部允许
FactoryPlant.DisallowTypes=HTNK       ; 科技类型列表；空表示不排除
FactoryPlant.MaxCount=-1              ; 整数，默认 -1（无限制）
```

`ExcludeFromMultipleFactoryBonus` 让该建筑不计入 `MultipleFactory=` 遍历的工厂数量。它在其他位置仍然有效：EVA 的资金提示和 House 的原始分类计数器都保留它。该键只对 `Factory=` 建筑有意义；其他类型不会读取这个计数。

带有非空 `FactoryPlant.AllowTypes` 或 `DisallowTypes` 列表的 `FactoryPlant` 建筑会成为受限工厂。它不进入普通的 House+140 工厂系数列表。每次计算某个科技类型的价格时都会遍历受限列表：`AllowTypes` 非空时目标必须在其中，命中 `DisallowTypes` 则排除，`MaxCount` 限制同一种建筑为该目标计数的次数。`MaxCount=0` 禁用该类型，负值为无限制。Ares 的 `FactoryPlant.Multiplier` 仍会折算进结果。只要两个列表任一非空，即使 `FactoryPlant=` 为 no 也会注册：Phobos 只检查列表，然后直接读取建筑自己的造价优惠字段。

这两个键都是 Rules 键，不是 ART 键。存在这些键时，如果游戏把 Phobos 开关留在 Auto，Phobos 会启用；`[General] Phobos=no` 会让它们保持原版行为。

## 原版位置

- Phobos 的 `HouseClass_ExcludeFromMultipleFactoryBonus`（`0x4FF9C9`、`0x4FFA99`，`src/Ext/House/Hooks.cpp:542-559`）在建筑加入或离开 House 时，按 `BuildingTypeExt::ExcludeFromMultipleFactoryBonus` 更新 House 的 `Num*_NonMFB` 计数。
- Phobos 的 `HouseClass_GetFactoryCount`（`0x500910`，`Hooks.cpp:561-573`，跳过 `0x50095D`）返回 `HouseExt::GetFactoryCountWithoutNonMFB`：减去对应的 `Num*_NonMFB` 并在零处截断（`src/Ext/House/Body.cpp:515-558`）。VERA 只在 `factory::time_to_build_inputs`（`factory_world.rs`）读取这个结果；原始计数器仍供 EVA 使用。
- Phobos 的 `BuildingClass_Unlimbo_FactoryPlant`（`0x441501`，`src/Ext/Building/Hooks.cpp:433-450`，跳过 `0x441553`）把带有任一目标列表的建筑放进 `HouseExt::RestrictedFactoryPlants`，而不是普通 House+140 列表。
- Phobos 的 `BuildingClass_Captured_FactoryPlant1/2`（`0x448A31`、`0x449149`，`Hooks.cpp:452-495`）在换主时把它从旧 House 移除并加入新 House。
- Phobos 的 `TechnoTypeClass_CostOf_FactoryPlant`（`0x711F39`）和 `TechnoTypeClass_RefundAmount_FactoryPlant`（`0x711FDF`，`src/Ext/TechnoType/Hooks.cpp:98-124`）在原生造价/退款公式读取前，把栈上的 FactoryPlant 系数乘以 `HouseExt::GetRestrictedFactoryPlantMult`。
- `GetRestrictedFactoryPlantMult`（`src/Ext/House/Body.cpp:560-609`）按顺序遍历受限列表，按 `ArrayIndex` 应用 `FactoryPlant.MaxCount`，检查 `AllowTypes`/`DisallowTypes`，乘上对应的 `*CostBonus`，最后返回 `1.0 - (1.0 - mult) * TechnoTypeExt::FactoryPlant_Multiplier`。
- VERA 把规则保存在 `ObjectType`（`exclude_from_multiple_factory_bonus`、`factory_plant_allow_types`、`factory_plant_disallow_types`、`factory_plant_max_count`），把受限列表保存在 `HouseBaseState::restricted_plants`，把按目标的系数保存在 `HouseCostFactors::restricted_factory_plant`。`Simulation::cost_of`、`type_refund`、击杀经验造价和退款路径都通过 `HouseState::cost_factors_for(object)` 取系数，因此同一个系数会进入所有生产价格。

## 残留

- `FactoryPlant.MaxCount` 只统计受限列表。非受限工厂仍按普通 House+140 系数累计，不受该键限制。
- Phobos 的 `FactoryPlant_Multiplier` 存储为 `float`；VERA 的 Ares 字段是 binary64，在最终公式中收窄到 binary32。收窄丢失低位时，结果可能与 Phobos 相差一个 f32 ulp。
- `FactoryPlant.AllowTypes` 或 `DisallowTypes` 中未注册的科技类型永远不会匹配，该工厂对该目标不产生效果。
- RA2 AI 基地防御的造价权重和 House 武力值统计仍使用目标类型确定前抓取的 House 宽系数。受限工厂因此会影响玩家价格、退款和击杀经验，但不影响这两项 AI 统计。
