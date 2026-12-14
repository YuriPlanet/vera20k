---
layout: default
title: "武装建筑警戒重试延迟"
lang: zh-CN
---

# 武装建筑警戒重试延迟

两个可选键会替换武装建筑在重新检查能否攻击之前等待的原版延迟。`[General] BuildingGuardRetryDelay=` 设置全局延迟，`[BuildingType] GuardRetryDelay=` 为单个类型覆盖它。两者都以帧为单位，可填写一个整数，或用逗号分隔的两个整数表示包含两端的范围。它们存在于每个构建中：规则、模式或地图含有其中任一键时，就会为该游戏开启 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）。

```ini
[General]
BuildingGuardRetryDelay=10,20  ; 帧，默认未设置（沿用原版 AARate 延迟）
[BuildingType]
GuardRetryDelay=7              ; 帧，默认未设置（沿用 [General]）
```

两个键都未设置时，武装建筑保持 `[Guard] AARate` 的原版延迟：`AARate * 900` 加上一次 Scenario `Random(0, 2)` 抽取。这条规则适用于普通武装建筑和驻军建筑：建筑拥有武器、不是 EMP 炮、不是空驻军，且其 `Mission_Guard` 没有可交给 `Mission_Attack` 的目标时，会进入武装分支。类型键优先于全局键。单值直接返回该帧数，不抽取随机数；双值范围会用一次包含两端的 Scenario RNG 抽取。`<default>`、`none` 或 `<none>` 会把键清除，回到继承值；空值或其它无法解析的写法保留之前的值。该键只对 BuildingType 生效。

`Phobos=no` 时两个键都不生效：武装分支保留 `AARate` 与其 `Random(0, 2)` 抽取。开启 Phobos 但两个键都未设置时，也保持原版路径。

来源：Phobos 的 `HandleArmedBuildingGuard`（`src/Ext/Building/Hooks.cpp:1278`）在武装返回处先于原版主体作答：类型的 `BuildingTypeExt::GuardRetryDelay` 是 `Nullable<PartialVector2D<int>>`，全局 `RulesExt::Global()->BuildingGuardRetryDelay` 作为回退；`GeneralUtils::GetRangedRandomOrSingleValue` 对单值直接返回 `X`，对范围抽取 `RandomRanged(X, Y)`（`src/Utilities/GeneralUtils.cpp:61`）。钩子 `0x4496FB`（`BuildingClass_Mission_Guard_Armed`）跳过原版的 `ftol(AARate * 900) + ScenarioClass::Instance->Random(0, 2)` 主体。类型键在 `src/Ext/BuildingType/Body.cpp:258` 读取，全局键在 `src/Ext/Rules/Body.cpp:579` 读取。

## VERA20K 中的归属

- `rules/ini_value.rs` — `read_phobos_nullable_partial_int_pair`，即 `Nullable<PartialVector2D<int>>` 的清除 token 与就地双整数扫描。
- `rules/object_type.rs` — 每类型的 `guard_retry_delay` 字段及其 `guard_retry_delay()` 访问器，仅对 BuildingType 读取。
- `rules/object_type/reader.rs` — 在 Phobos 作用域内读取 BuildingType 的 `GuardRetryDelay=`。
- `rules/phobos_globals.rs` — `[General] BuildingGuardRetryDelay=` 及其未设置的构造默认值。
- `rules/ruleset/config_hash.rs` — 设置值进入独立的摘要块，因此未使用这两个键的游戏保持旧的 Phobos 与原版摘要。
- `sim/world/techno_ai/building_missions.rs` — 武装 `mission_guard` 返回处：先类型键，再全局键，最后原版 `AARate` 路径。

## 残留差异

- Phobos 的武装分支在取延迟之前还会检查 `pThis->FirstActiveSWIdx() >= 0`。VERA20K 的武装分支已有 EMP、空驻军与目标判断，但没有活动超级武器索引的判断；具有活动超级武器索引的建筑沿用 VERA20K 现有决策。触发条件：带有活动超级武器索引的武装建筑；原版建筑数据不会在该路径上触发它。
