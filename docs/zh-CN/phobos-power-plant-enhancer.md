---
layout: default
title: "可选的 Phobos 电厂增强器"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 电厂增强器

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

每份构建（包括发布构建）都带这个 Phobos 功能；游戏规则里出现它的任一键时，这个键会为这局游戏打开 Phobos（见[开关](phobos.md#phobos开关)）。零售数据不含这些键，因此零售对局按原版运行。建筑可以提高附近电厂的输出、缩放电厂受损后的输出损失，并在放置电厂时显示增强器的范围。

```ini
[SOMEBUILDING]                     ; rulesmd.ini BuildingType
PowerPlantEnhancer.AffectTypes=    ; 此建筑增强的 TechnoTypes
PowerPlantEnhancer.PowerPlants=    ; 已弃用的别名；AffectTypes 存在时替换它
PowerPlantEnhancer.Range=0         ; 格数，0 表示任意距离
PowerPlantEnhancer.Amount=0        ; 加到每座被增强的电厂
PowerPlantEnhancer.Factor=1.0      ; 乘到每座被增强的电厂
PowerPlantEnhancer.MaxCount=-1     ; 每座电厂允许的此类增强器数量，<= 0 不限
PowerPlant.DamageFactor=1.0        ; 0 忽略损伤，1 为原版损失

[AudioVisual]                      ; rulesmd.ini
ShowPowerPlantEnhancerRange=true

[Phobos]                           ; RA2MD.INI
ShowPowerPlantEnhancerRange=false
```

当建筑的列表非空，且 `Amount` 不为 0 或 `Factor` 不为 1 时，它就是增强器。Phobos 的 `BuildingClass_GetPowerOutput_Enhancer` 钩子（`0x44E826`）替换了原版的输出求和：

- 没有电（`HasPower` 为假）或处于 EMP 下的电厂输出为 0；
- 所有者的每个增强器，只要处于活动状态、有电、其列表点名了该电厂（或已装升级）的类型、与电厂的 `ObjectClass::Distance_To` 距离（`0x5F6440`，平面距离，再减去电厂地基）在 `Range` 以内，且数量未超过该类型的 `MaxCount`，就对输出乘以 `Factor` 并加上 `Amount`（`BuildingTypeExt::GetEnhancedPower`）；
- 乘过系数的输出先取整，再按健康度经 `DamageFactor` 缩放，`Amount` 在健康度缩放之后才相加。

同一份 `AffectTypes` 列表也会在 `[General] UnitPowerDrain=yes` 时增强在场的步兵、载具和飞机：每个存活实例的正向产出由 `BuildingTypeExt::GetUnitPower` 替换，消耗保持不变。见[单位耗电](phobos-unit-power.md#单位上的电厂增强器)。

`PowerPlant.DamageFactor` 只从 `[BuildingType]` 读取；写在单位或飞机类型上的同名键会被忽略，也不会开启 Phobos。输出 300 的电厂在生命值为 50% 时，若系数为 0.5，输出为 225：损失的 150 电力先按 0.5 缩放再扣减。系数 0.0 时仍输出完整的 300。

放置建筑时，当前玩家的每个活动增强器，只要点名了正在放置的类型且设有范围，就会画出自己的范围环——前提是两个开关都开着，且增强器位于地基中心 1.5 个范围以内（`TacticalClass_DrawRadialIndicator_Building_Extras`、`0x6DBEA3`）。

## VERA20K 的归属

- `rules/object_type.rs`：逐类型的键，用 Phobos 的读取器读取（`Valueable<Leptons>` 走 `ReadDouble`，`Factor` 用 `Nullable<float>`，其 `<default>` 与 `none` 会把它重置为 0）。
- `rules/phobos_power_plant_enhancer.rs`：`[AudioVisual]` 开关。
- `sim/power_system.rs`：阵营电力评估中的 `enhanced_power`、`enhanced_unit_power` 与 `scaled_power_plant_output`；`util/native_x87.rs` 的 `object_planar_distance` 是共用的 `0x5F6440` 算术。
- `app/presentation/radial_indicators.rs`：放置时的范围环；`app/persistence/phobos_settings.rs` 读取客户端开关。

## 残留

- 增强器按阵营的建筑顺序应用，而不是 Phobos 的列表顺序（离开 Limbo 与占领的顺序）。只有不同类型增强器系数的浮点乘积，取整结果可能不同。
- Phobos 的 `BuildingClass_GetRadialIndicatorRange_Extras`（`0x45670D`）会给选中的增强器画出自己的范围环，未移植。
- `[AudioVisual] ShowPowerPlantEnhancerRange=` 从每个场景的规则里读取。Phobos 是和其他 `RulesExt` 标量（`LoadBeforeTypeData`、`0x679A15`）一起读的，这些标量比场景活得久，因此只有更早的地图设过的值会残留下来。
- 放置范围环画在增强器的 `GetCoords` 高度，而不是格子地面高度（`0x578080`）；对站在平整地基上的建筑，两者一致。
- `PowerPlant.DamageFactor=1` 时，VERA20K 保留原版 x87 的输出×健康度乘积，会做截断。Phobos 用 `/arch:SSE2` 构建，乘积按就近舍入：某些健康度下，受损电厂给出的电力会比 Phobos 少 1。2^24 及以上的输出在 Phobos 里会经过 binary32 乘积，这种情况也没有建模。
