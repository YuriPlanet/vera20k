---
layout: default
title: "Ares辐射类型"
lang: zh-CN
---

# Ares辐射类型 <a id="ares-radiation-types"></a>

[English](../ares-radiation.md) · **简体中文** · [Deutsch](../de/ares-radiation.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


安装的Ares3.0没有实时辐射型机制。恢复的源仍然带有`Enum/RadTypes.cpp`（带有`Warhead`，`Color`，`DurationMultiple`，`ApplicationDelay`，`LevelMax`，`LevelDelay`，`LightDelay`，`LevelFactor`，`LightFactor`和`TintFactor`的`[RadiationTypes]`枚举）和武器`Rad_Type`指针，但3.0 DLL永远不会读取其中任何一个：

- DLL 中不存在 `RadType::LoadFromINI`。仅存在构造函数`10008A90`、`LoadFromStream` `10008C50` 和`SaveToStream` `10008DD0`，唯一的分配是`LoadHelper::Process<RadType>` `10004100`，它从保存流重建数组。 `RulesExt:: LoadBeforeTypeData` (`1002AEF0`) 加载通用先决条件、装甲、光标和隧道，而不是`RadType::LoadFromINIList`。没有 DLL 函数引用 `DurationMultiple`、`ApplicationDelay`、`LevelMax`、`LightDelay`、`LevelFactor` 或 `TintFactor`。
- `WeaponTypeExt::ExtData::LoadFromINIFile` (`10055520`) 读取不到 `RadType` 密钥； `Rad_Type` (+0xAC) 由构造函数`100548B0` 清除并且仅被序列化。
- `Ext/WeaponType/Hooks.RadSite.cpp` (`4691D5`, `65B593`, `65B5CE`, `65B63E`, `65B6A0`, `65B6CA`, `65B6F2`, `65B73A`, `65B843`, `65B8B9`, `487CB0`) 中 `Rad_Type` 的每个 RadSite 使用者都被注释掉并且不存在来自 3.0 钩子表。

因此，玩 Ares 的游戏保留零售辐射所有者（`sim::radiation`，规则 `Rad*` 键），并且既不读取 `[RadiationTypes]` 也不读取武器 `RadType=`。 `phobos` 构建将Phobos所有者（`rules::phobos_radiation`、`docs/phobos-custom-radiation.md`）保留在其中，就像在任何其他游戏中一样；没有第二个要合并的目录。

| gamemd 钩子 | Ares.dll | 名称 |处置|
| --- | --- | --- | --- |
| `0x65B5FB` | `10056DB0` | RadSiteClass_Radiate_UnhardcodeSnow | ported: `RadSite::activate_light` skips the snow-theater red/blue -128 substitution when the game plays Ares |

残差：范围内无残差。列出的键在 Ares 3.0 中无效。
