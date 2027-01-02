---
layout: default
title: "可选的 Phobos 仅陆地副武器序列"
lang: zh-CN
---

# 可选的 Phobos 仅陆地副武器开火序列

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

尤里的复仇会让下水的步兵在水面播放 `SecondaryFire` 与 `SecondaryProne` 序列。`InfantryClass::Do_Action` 的水上重映射（`0x0051D7DE..0x0051D83D`）没有把 40、41 两个动作记录放进表里，因此士兵在水上播放的是陆地序列。Phobos 的 `InfantryClass_DoAction_Water` 钩子（`0x51D7E0`，五个字节）把这两个记录改投到 `WetAttack`（记录 22，`0x51D82F`），并提供键来恢复原版行为。

```ini
[General]
SecondaryFireSequenceLandOnly=true ; 布尔值，默认 true

[SOMEINFANTRY]                      ; art.ini 里的 Image 节
SecondaryFireSequenceLandOnly=      ; 布尔值，默认继承 [General]
```

钩子只在 `Do_Action` 的水上分支生效：`MovementZone` 为 `AmphibiousDestroyer`、站在 Water 或 Beach 格（`2` 或 `6`，且不在桥上）的单位。该分支的其他记录保持原有目标：`Ready`、`Prone` 改投 `Tread`（16），`Walk`、`Crawl` 改投 `Swim`（17），`Attack`、`FireProne` 改投 `WetAttack`（22），`Idle1..4` 改投 18..21。`SecondaryFireSequenceLandOnly` 把 40、41 也加进 `WetAttack` 目标；设为 `false` 时它们落入水上分支的 `other` 分支，也就是尤里的复仇原本的行为。开火本身不变——武器、射速和开火帧仍由武器与该类型的美术决定——承载它的序列变成 `WetAttack`，由该序列自己的帧与延迟决定开火时机。

步兵图像键是可空值。键缺失时继承 `[General]`，键存在时以图像节为准；后续某次规则读取的 Image 节没有该键时，保留此前读到的值，这与 `InfantryTypeClass::ReadINI`（`0x005246A1..0x0052472D`）每次读取 Image 节的行为一致。只为 `[InfantryTypes]` 节读取，因此写在载具或建筑 Image 节上的同名键不产生效果。

该功能与其他 Phobos 输入一样按键开启（[Phobos 开关](phobos.md#the-phobos-switch)）；`[General] Phobos=no` 仍然优先。两个键都未设置、也没有 `[General] Phobos=` 时，游戏在水上播放原版的陆地序列。

## VERA20K 中的归属

- `rules/object_type.rs` — `InfantryArt` 在每次规则读取时从 Image 节读取 `SecondaryFireSequenceLandOnly`；`project_infantry_art` 把它投射到类型（`ObjectType::secondary_fire_sequence_land_only`）。
- `rules/ruleset/general.rs` — `[General] SecondaryFireSequenceLandOnly`，默认 true。
- `rules/ruleset/country_side.rs` — `secondary_fire_sequence_land_only_for` 在 Phobos 开关下、仅对步兵类型按“图像值、`[General]`”的顺序解析。
- `sim/movement/infantry_action.rs` — `remap_water_action` 持有水上重映射表，含 Phobos 的这一对记录；`infantry_do_action` 对水上 `AmphibiousDestroyer` 调用它。
- `rules/ruleset/config_hash.rs` — 该键改变解析结果时进入多人规则摘要，因为它改变了承载开火序列的那一组帧。

`[General] OnlyUseLandSequences` 是同一钩子的提前返回：启用后，`Do_Action` 在水面也会保留原本请求的动作记录，因此 `Walk`、`Crawl`、`Attack`、`FireProne` 继续使用陆地序列，而不走水上重映射。VERA20K 已在 `remap_water_action` 中实现该键；ART 上的类型级键见[步兵与载具扩展页](phobos-infantry-vehicle-extensions.md)。
