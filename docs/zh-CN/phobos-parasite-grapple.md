---
layout: default
title: "Phobos 自定义寄生与乌贼缠绕"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 自定义寄生与乌贼缠绕

每个 VERA20K 构建都包含此 Phobos 功能。下列任意键或 `[General] Phobos=yes` 都会打开本局的 Phobos 开关。开关关闭（包括显式 `[General] Phobos=no`）时所有新键都被忽略：秒杀只作用于步兵，寄生咬合固定使用 `[CombatDamage] DefaultSparkSystem` 且无法关闭，乌贼缠绕播放原版 `SQDG`。

```ini
[General]                              ; rulesmd.ini
Phobos=yes                             ; 可选的开关开启项

[AudioVisual]
Parasite.GrappleAnim=SQDG             ; 全局缠绕动画，默认 SQDG

[CombatDamage]
DefaultSparkSystem=SPARKS             ; 原版默认火花系统
Parasite.DisableParticleSystem=no     ; 全局布尔值，默认 no

[SOMEWARHEAD]                          ; a [Warheads] entry
Parasite.ParticleSystem=              ; 可空类型；未设置继承 DefaultSparkSystem
Parasite.DisableParticleSystem=       ; 可空布尔值；未设置继承全局值
Parasite.CullingTarget=infantry       ; AffectedTarget 标志，默认 infantry
Parasite.GrappleAnim=                 ; 可空动画；未设置继承全局值
```

## 解析与优先级

- `Parasite.ParticleSystem` 按名称（不区分大小写）解析已注册的 `[ParticleSystems]` 类型。`<default>`、`none` 和 `<none>` 会清除它并回退到 `DefaultSparkSystem`；缺失或空值保留之前的值（默认未设置）；未知名称被忽略并保留之前的值。
- `Parasite.DisableParticleSystem` 是 `Nullable<bool>`：未设置时继承 `[CombatDamage] Parasite.DisableParticleSystem`（默认 `false`）。`<default>`、`none` 和 `<none>` 清除覆盖，无效读取保留之前的值。
- `Parasite.CullingTarget` 是 Phobos 的 `AffectedTarget` 标志列表：`land, water, empty, infantry, units, buildings, aircraft, all, none`，使用逗号分隔且不区分大小写。缺失时保持弹头默认值 `infantry`；出现任意未知 token 会使整次读取失败并保留之前的值。判定调用 `IsTechnoEligible` 时使用 hook 的默认参数 `considerAircraftSeparately=false`：`all` 总是允许；包含任意 `AllContents` 位（`infantry`、`units`、`buildings`、`aircraft`）时，步兵检查 `infantry`，载具检查 `units`，飞机检查 `units` 位，1x1 的 `IsStrange` 建筑也检查 `units` 位而非 `buildings`；若这些内容位都不存在，则任意非 `none` 标志都会允许所有单位。因此 `units` 也会秒杀飞机，而单独的 `aircraft` 因为没有 `units` 位不会秒杀飞机，需与 `units` 组合；`none` 关闭秒杀。
- `Parasite.GrappleAnim` 与 `[AudioVisual] Parasite.GrappleAnim` 通过 `AnimTypeClass::FindIndex`（不区分大小写）解析动画。优先级为弹头 > `[AudioVisual]` > 原版 `SQDG`。`none` / `<none>` 表示显式关闭动画，会同时压制全局值和原版回退；`<default>` 与未知名称会被忽略并保留之前的值（未设置时继承下一级）。

## 运行时效果

- 秒杀判定替换普通 ParasiteClass AI 中原版的 `WhatAmI() == Infantry` 测试。被允许的目标会以自身当前生命值作为伤害并忽略防御，行为与原版步兵秒杀完全一致（除非 `ReceiveDamage` 拒绝，否则一口即死）。该判定不改变海军缠绕阶段中原版独立的 `Culling=` 检查。
- 对未被秒杀的目标，咬合会在目标位置生成 `Parasite.ParticleSystem`（或 `DefaultSparkSystem`），除非 `Parasite.DisableParticleSystem` 最终为 true。后续咬合 `Anim[dir8]`、掀翻和普通伤害逻辑保持不变。
- 缠绕 phase 0 使用原版 `0x600` 绘制标志在目标位置构造选中的缠绕动画。如果解析结果为显式 `none`（或动画未注册），则不创建动画，但缠绕仍会正常开始并推进。

## 扑空

恐怖机器人、警犬或巨型乌贼跳到时，如果目标已经消失或不再有效，就回到起跳的格子。若那一格已被别的单位占住，原版会直接删除跳跃者。开启 Phobos 后，它改为落在最近的可站立格子，面朝北；找不到这样的格子时才被删除（`ParasiteClass_TryInfect_MissBehaviorFix`，hook `0x62AA32`）。与 Phobos 不同，VERA 只在该格有桥面时才把它算作在桥上。

## 原生位置

- gamemd `ParasiteClass_AI`（起点 `0x629FD0`；hook 位于 `0x62A0AA`，5 字节）：原版 `WhatAmI() == 0xF` 步兵判断被替换为 Phobos `IsTechnoEligible`；允许路径返回 `0x62A0B7`，拒绝路径返回 `0x62A0D3`。
- gamemd `ParasiteClass_AI`（hook 位于 `0x62A0D3`，5 字节）：替换原版粒子系统创建；禁用时跳过创建，否则在目标坐标创建所选粒子系统并返回 `0x62A108`。
- gamemd `ParasiteClass::UpdateSquidGrapple`（起点 `0x6297F0`；hook 位于 `0x6298CC`，5 字节）：替换原版 `"SQDG"` 查找（`0x83665c`，`AnimTypeClass::FindIndex` `0x427CB0`）为可空索引链；返回 `0x6298D6`，由现有的 `cmp eax,-1` 在无动画时跳过创建。Phobos 将该 hook 命名为 `ParasiteClass_AI_GrippleAnim`。
- Phobos `src/Ext/Techno/Hooks.cpp`（`ParasiteClass_AI_CullingTarget`、`ParasiteClass_AI_ParticleSystem`、`ParasiteClass_AI_GrippleAnim`）、`src/Ext/WarheadType/Body.h/.cpp`、`src/Ext/Rules/Body.h/.cpp`、`src/Utilities/TemplateDef.h`、`src/Utilities/Enum.h` 和 `src/Utilities/EnumFunctions.cpp`。

## VERA20K 的归属

- `rules/ini_value.rs`、`rules/warhead_type.rs`、`rules/ruleset/general.rs`、`rules/combat_damage.rs` 与 `rules/ruleset/loading.rs`：在 `RulesPassProcessor` 的有序规则趟次中逐层解析这些键（后续层省略键或写入 Phobos 读取失败的值时保留之前层的有效值），再投影保留值。
- `rules/ruleset/country_side.rs`：`parasite_culling_target_for`、`parasite_disable_particle_system_for`、`parasite_particle_system_for` 与 `parasite_grapple_anim_for` 应用 Phobos 开关和回退规则。
- `rules/effect_asset_catalog.rs`：Phobos 开启时把自定义缠绕动画加入资源根。
- `rules/ruleset/config_hash.rs`：`phobos-parasite-settings-v1` 记录非默认寄生设置；原版与关闭 Phobos 的局保持旧摘要，此功能前的存档仍兼容。
- `sim/combat/parasite.rs`：咬合 AI 中的秒杀与粒子系统选择。
- `sim/combat/parasite_grapple.rs`：phase 0 的缠绕动画选择。