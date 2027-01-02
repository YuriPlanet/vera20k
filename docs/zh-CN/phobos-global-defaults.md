---
layout: default
title: "Phobos 部分原版与 Ares 语句的全局默认值"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 部分原版与 Ares 语句的全局默认值

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

有五个键原本必须在每个对象上单独书写，现在可以全局给出一次默认值：

```ini
[General]
DefaultToGuardArea=false      ; 布尔值

[CombatDamage]
Warhead.PreventScatter=false  ; 布尔值

[AudioVisual]
Anim.ShouldUseCellDrawer=true ; 布尔值
LeptonMindControlOffset=70    ; 整数，单位 leptons
MindControlRingOffset=140     ; 整数，单位 leptons
```

每个全局值都是类型构造时的起始值。自己写了对应键的类型（或弹头）保留自己的值；只有完全没写的类型才采用全局值。键自己的读取器无法使用的文本按该读取器的结果处理：`ReadInt` 把空值或非数字偏移变成 0，而 Ares 的布尔键保留全局值。默认值分别是 70、140 leptons 与 `false`，也就是原版引擎和 Ares 本来就使用的值，因此没有设置这些键的 mod 与原版表现完全一致。

`[CombatDamage] Warhead.PreventScatter=` 是 Ares `[Warhead] PreventScatter=` 的默认值：没有自己键的弹头不再使被命中的单位散开。与 Ares 的键一样，它只在 Ares 生效时有意义，因为 Phobos 替换的是 Ares 的散开调用。

`[AudioVisual] LeptonMindControlOffset=` 是 Ares 每类型 `LeptonMindControlOffset=` 的默认值：绘制心灵控制连线起点时，加到被控制单位 Z 坐标上的高度（leptons）。类型自己的键优先。

`[AudioVisual] MindControlRingOffset=` 是原版每类型 `MindControlRingOffset=` 的默认值：在被控制单位位置绘制控制圆环的高度。每类型的键是 gamemd 读取的，所以无论 Ares 是否生效都优先。

`[General] DefaultToGuardArea=` 作为每个 TechnoType 的 `DefaultToGuardArea=` 构造初始值；自己写了该键的类型保留自己的值。`[AudioVisual] Anim.ShouldUseCellDrawer=` 作为每个 AnimType 的 ART `ShouldUseCellDrawer=` 构造初始值；ART 段写入有效布尔值时保留自己的值，缺失、空值或无效文本保留该初始值（原生 `ReadBool` 返回其默认参数）。两个默认值都是原版引擎原本的起始值（`false` 与 `true`）。

五个键都是 Phobos 键：只设置其中一个，游戏就会启用 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）。Phobos 关闭，或启动设置为 **Off** 时，每个类型保留自己的值或原版构造值（70、140、`false`、`false` 与 `true`），而 Ares 的每类型 `PreventScatter=` 与原版 `MindControlRingOffset=` 仍然生效。

来源：Phobos 在 `src/Ext/Rules/Body.h` 中把这三个值声明为 `RulesExt` 字段（`Warhead_PreventScatter` 第 553 行，`LeptonMindControlOffset` 与 `MindControlRingOffset` 第 443-444 行），并在 `src/Ext/Rules/Body.cpp` 中读取（`[CombatDamage]` 第 659 行，`[AudioVisual]` 第 101-102 行）。两个偏移通过 `src/Ext/TechnoType/Body.cpp` 的 `DEFINE_HOOK(0x711835, TechnoTypeClass_CTOR, 0x5)`（第 1945-1956 行）写入每个新类型，早于类型自身 INI 的读取；随后类型自己的读取（`0x00714570`、`0x00714350`）覆盖它们。`Warhead.PreventScatter` 由 `src/Misc/Hooks.Ares.cpp` 的 `AresPreventScatter_Override`（第 417 行）生效：它替换 Ares `+0x4ADE0` 与 `+0x4BA40` 处的 `TechnoClass_ReceiveDamage` 散开调用，只有弹头的可空值与全局值都不禁止散开时才调用 `Scatter`。

## VERA20K 中的归属

- `rules/combat_damage.rs` — `phobos_warhead_prevent_scatter`，`[CombatDamage]` 的值，经 Phobos 开关读取，默认 `false`。
- `rules/ruleset/general.rs` — `phobos_lepton_mind_control_offset`、`phobos_mind_control_ring_offset`、`phobos_default_to_guard_area` 与 `phobos_anim_should_use_cell_drawer`。
- `rules/ares_warhead.rs` — `AresWarheadRules::seed_prevent_scatter`，把全局值应用到弹头战斗规则的唯一操作。
- `rules/art_data.rs` — `apply_phobos_anim_cell_drawer_default` 为 ART 的 `ShouldUseCellDrawer=` 没有有效布尔值的 AnimType 写入默认值。
- `rules/ruleset/loading.rs` — `apply_phobos_global_defaults` 在 Phobos 开关决定之后运行一次：把每个全局值写入自身 section 没有该键的 TechnoType、AnimType 与弹头，且仅在 Phobos 生效时运行。未知 `RadSiteWarhead=` 创建的保留弹头也会应用 `Warhead.PreventScatter=`。
- `sim/capture_manager.rs` — 控制连线的起点 Z 与圆环高度读取这两个类型字段。

## 存档兼容

在本次移植之前写下的存档保留其写入时的规则 INI，因此现在加载会应用 mod 早已设置的这些键；存档布局本身不变。
