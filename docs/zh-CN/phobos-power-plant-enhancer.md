---
layout: default
title: "可选的 Phobos 发电厂增强器"
lang: zh-CN
---

# 可选的 Phobos 发电厂增强器 <a id="optional-phobos-power-plant-enhancers"></a>

[English](../phobos-power-plant-enhancer.md) · **简体中文** · [Deutsch](../de/phobos-power-plant-enhancer.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行建造，让建筑物提高附近发电厂的输出，衡量发电厂的损坏损失，并在放置发电厂时显示增强剂的范围。

```ini
[SOMEBUILDING]                     ; rulesmd.ini BuildingType
PowerPlantEnhancer.PowerPlants=    ; BuildingTypes this building enhances
PowerPlantEnhancer.Range=0         ; cells, 0 for any distance
PowerPlantEnhancer.Amount=0        ; added to each enhanced plant
PowerPlantEnhancer.Factor=1.0      ; multiplies each enhanced plant
PowerPlantEnhancer.MaxCount=-1     ; enhancers of this type per plant, <= 0 unlimited
PowerPlant.DamageFactor=1.0        ; 0 ignores damage, 1 is the stock loss

[AudioVisual]                      ; rulesmd.ini
ShowPowerPlantEnhancerRange=true

[Phobos]                           ; RA2MD.INI
ShowPowerPlantEnhancerRange=false
```

当建筑物的列表非空且 `Amount` 不为 0 或 `Factor` 不为 1 时，建筑物就是增强器。Phobos 的 `BuildingClass_GetPowerOutput_Enhancer` 钩子 (`0x44E826`) 替换库存输出总和：

- 没有电源 (`HasPower`) 或 EMP 输出为 0 的工厂；
- 每个所有者的增强器都处于活动状态，有动力，命名植物（或已安装的升级）类型，位于植物的`Range`内`ObjectClass::Distance_To`（`0x5F6440`，平面，减去植物的基础），并且位于其类型的`MaxCount`乘以`Factor`并添加`Amount`（`BuildingTypeExt::GetEnhancedPower`）；
- 因子输出经过四舍五入，通过 `DamageFactor` 按健康状况进行缩放，并在健康状况缩放后添加金额。

当放置建筑物时，当两个开关都打开且增强器位于基础中心 1.5 个范围内时（`TacticalClass_DrawRadialIndicator_Building_Extras`、`0x6DBEA3`），当前玩家的每个激活增强器（命名放置类型并具有范围）都会绘制其范围环。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs`：每个类型的密钥，用Phobos的阅读器读取（`Valueable<Leptons>`到`ReadDouble`，`Nullable<float>`用于`Factor`，其`<default>`和`none`将其重置为0）。
- `rules/phobos_power_plant_enhancer.rs`：`[AudioVisual]` 开关。
- `sim/power_system.rs`：众议院权力评估中的`enhanced_power`和`scaled_power_plant_output`； `util/native_x87.rs` 的`object_planar_distance` 是共享的`0x5F6440` 算术。
- `app/presentation/radial_indicators.rs`：放置环； `app/persistence/phobos_settings.rs` 读取客户端开关。

## 残差 <a id="residuals"></a>

- 增强器适用于房屋的建筑顺序，而不是Phobos的列表顺序（脱离困境和捕获顺序）。只是不同增强剂类型的因子的浮动乘积可以不同地舍入。
- Phobos 的 `BuildingClass_GetRadialIndicatorRange_Extras` (`0x45670D`) 为选定的增强器提供了自己的射程环，但未移植。
- `[AudioVisual] ShowPowerPlantEnhancerRange=` 是从每个场景的规则中读取的。 Phobos 与其他 `RulesExt` 标量（`LoadBeforeTypeData`、`0x679A15`）一起读取它，这些标量比场景寿命更长，因此只有早期地图集才会携带该值。
- 放置环是在增强器的 `GetCoords` 高度而不是单元底板高度 (`0x578080`) 处绘制的；两人同意在平坦的地基上建造一座建筑。
- 凭借`PowerPlant.DamageFactor=1`，VERA20K 保留了输出和健康状况的 x87 产品，这会砍掉。 Phobos 是用 `/arch:SSE2` 构建的，因此其产品四舍五入到最接近的值：在某些健康值下，受损植物提供的能量比 Phobos 少 1 个。 Phobos 通过二进制 32 产品传递的 2^24 及更多输出也没有建模。
