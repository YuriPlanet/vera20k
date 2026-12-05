---
layout: default
title: "Ares 的辐射类型"
lang: zh-CN
---

# Ares 的辐射类型

已安装的 Ares 3.0 没有生效的辐射类型机制。复原出的源码仍带有 `Enum/RadTypes.cpp`（一个 `[RadiationTypes]` 枚举，含 `Warhead`、`Color`、`DurationMultiple`、`ApplicationDelay`、`LevelMax`、`LevelDelay`、`LightDelay`、`LevelFactor`、`LightFactor` 与 `TintFactor`）以及武器上的 `Rad_Type` 指针，但 3.0 的 DLL 从不读取其中任何一项：

- DLL 中不存在 `RadType::LoadFromINI`。只有构造函数 `10008A90`、`LoadFromStream` `10008C50` 与 `SaveToStream` `10008DD0`，唯一的分配点是 `LoadHelper::Process<RadType>` `10004100`，它从存档流重建数组。`RulesExt::LoadBeforeTypeData`（`1002AEF0`）加载通用先决条件、装甲、光标与隧道，从不调用 `RadType::LoadFromINIList`。没有任何 DLL 函数引用 `DurationMultiple`、`ApplicationDelay`、`LevelMax`、`LightDelay`、`LevelFactor` 或 `TintFactor`。
- `WeaponTypeExt::ExtData::LoadFromINIFile`（`10055520`）不读取任何 `RadType` 键；`Rad_Type`（+0xAC）由构造函数 `100548B0` 清零，且只参与序列化。
- `Ext/WeaponType/Hooks.RadSite.cpp` 中所有使用 `Rad_Type` 的 RadSite 代码（`4691D5`、`65B593`、`65B5CE`、`65B63E`、`65B6A0`、`65B6CA`、`65B6F2`、`65B73A`、`65B843`、`65B8B9`、`487CB0`）都被注释掉，也不在 3.0 的钩子表里。

因此，玩 Ares 的对局保留原版辐射归属（`sim::radiation`，规则里的 `Rad*` 键），既不读 `[RadiationTypes]`，也不读武器上的 `RadType=`。`phobos` 构建则保留 Phobos 的实现（`rules::phobos_radiation`，见 `docs/en/phobos-custom-radiation.md`），与其他任何构建完全一致；不存在需要合并的第二套类型表。

| gamemd 钩子 | Ares.dll | 名称 | 处置 |
| --- | --- | --- | --- |
| `0x65B5FB` | `10056DB0` | RadSiteClass_Radiate_UnhardcodeSnow | 已移植：对局运行 Ares 时，`RadSite::activate_light` 跳过雪地场景的红/蓝 -128 替换 |

残留：范围内没有。上列键在 Ares 3.0 中不起作用。
