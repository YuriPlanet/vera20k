---
layout: default
title: "可选的 Phobos 矿场多运行动画"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 矿场多运行动画

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

矿石精炼厂平时只显示一个随储量切换的 `ActiveAnim`；这个键让它改用普通建筑的那套动画。它是 BuildingType 的 art 键，写在 `artmd.ini`：

```ini
[REFN]                              ; artmd.ini，BuildingType
Refinery.UseNormalActiveAnim=false  ; 布尔值
```

原版按储量挑选矿场动画：`0x445FE4`（位于 `BuildingClass::OnConstructionComplete @ 0x00445F80`）用储量总和除以 `Storage=`，按档位打开 `ActiveAnim`..`ActiveAnimFour` 之一；`0x450DAA`（`BuildingClass::UpdateAnimations @ 0x00450CBD`）在档位变化时换槽。其他建筑则在 `0x446183` 一次填满 `IdleAnim` 和四个 `ActiveAnim` 槽。

开启该键后，两个 Phobos 钩子跳过矿场分支——`0x445FE4` 跳到 `0x446183`，`0x450DAA` 跳到 `0x450F9E`——矿场因此像普通建筑一样开场，储量变化也不再动这些槽。

这个键在规则加载时从 ART 读取，只在 Phobos 开启的局里生效。VERA 的开关读规则、模式和地图，所以请加 `[General] Phobos=yes`（或任一 Phobos 规则键）；只写 ART 键不会打开 Phobos（[开关](phobos.md#the-phobos-switch)）。

## VERA20K 的实现位置

- `rules/art_data.rs` —— BuildingType ART 读取，默认 false。
- `rules/object_type` —— 从已安装 ART 投影的按类型标志。
- `sim/building_art.rs` —— 开场填充：矿场改用普通 `IdleAnim`/`ActiveAnim` 槽。
- `sim/building_art_storage.rs` —— 储量更新跳过档位换槽。
- `rules/ruleset/config_hash.rs` —— 该标志进入建筑槽位配置哈希。

## 残留

- ART 键本身不会打开 Phobos；一局需要规则主开关或任一 Phobos 规则键。
- 用该键存档、再在没有 Phobos 的局里读档时，已保存的动画槽保留；下一次储量更新会恢复原版的档位换槽。
