---
layout: default
title: "可选的 Phobos 本地视野屏幕抖动"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 本地视野屏幕抖动

每个 VERA20K 构建都包含此 Phobos 功能。游戏规则、模式或地图在 `[General]` 或 `[Warheads]` 列出的某个弹头段出现 `ShakeIsLocal`，或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开并启用它。开关关闭时，和 gamemd 一样，每次爆炸都会执行弹头的屏幕抖动写入。

```ini
[General]                  ; rulesmd.ini
ShakeIsLocal=false         ; boolean, default no

[SOMEWARHEAD]              ; a [Warheads] entry
ShakeIsLocal=              ; 布尔，默认取 [General]
```

弹头上的键是 Phobos 的 `Nullable<bool>`：`yes` 和 `no` 覆盖全局值，空值、`none` 或无效值则回落到 `[General]`。生效值为 yes 时，若爆炸点不在当前本地战场视野内，就跳过整个屏幕抖动代码块及其两次 Main RNG 抽取；伤害、动画和其他爆炸效果仍照常执行。可见性遵循原生 `TacticalClass::CoordsToClient`：战场矩形向左右各扩展 360 像素、向上下各扩展 180 像素，且边界包含在内。生效值为 yes 且爆炸点在该扩展视野内时，抖动正常播放。无头模拟没有本地相机，会将所有爆炸点视为可见。

## 原生位置

- `BulletClass_DetonateAtCoord`（`0x004690B0`）通常读取弹头的 `ShakeXlo`/`ShakeXhi` 和 `ShakeYlo`/`ShakeYhi` 两组值（`0x004690CE..0x0046912B`），经 `RandomRanged`（`0x0065C7E0`）在 `g_MainRng`（`0x00886B88`）上为每个非零轴抽取一次，顺序为 X 后 Y。
- Phobos 的 `BulletClass_Logics_NewChecks`（`0x4690D4`，hook `0x6`）先执行弹头触发条件检查（失败则返回 `GoToExtras=0x469AA4`），随后调用 `TacticalClass::CoordsToClient` 判断爆炸坐标是否可见。若生效的 `ShakeIsLocal` 为真且点不可见，则返回 `SkipShaking=0x469130`，跳过屏幕抖动代码块（包括两次 Main RNG 抽取），再继续普通爆炸主体。
- `RulesExt::ShakeIsLocal`（`[General]`，默认 false）与 `WarheadTypeExt::ShakeIsLocal`（`[Warhead]`，可空）分别由 `src/Ext/Rules/Body.cpp` 和 `src/Ext/WarheadType/Body.cpp` 读取，钩子在 `src/Ext/Bullet/Hooks.DetonateLogics.cpp`。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的可空 `ShakeIsLocal`。
- `rules/ruleset/general.rs`：`[General] ShakeIsLocal`。
- `rules/ruleset/country_side.rs`：`RuleSet::shake_is_local_for`，负责从弹头回落到全局并要求 Phobos 开关打开。
- `app/input/camera.rs`：`local_tactical_view` 按当前缩放构建战场世界像素矩形；`TacticalAdmission::of_state` 与 tick 驱动共用它，后者在每帧 tick 前通过 `Simulation::publish_local_tactical_view` 复制给模拟。
- `sim/combat/state.rs`：`LocalTacticalView::contains_world_point` 是原生扩展边界与闭区间可见判定的唯一实现，`projection_admitted` 委托给它。
- `sim/combat/world_receiver.rs`：爆炸的屏幕抖动代码块在抽取任一轴之前检查 `local_view_shows_coord`。