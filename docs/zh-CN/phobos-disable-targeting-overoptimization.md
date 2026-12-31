---
layout: default
title: "禁用目标选择的过度优化"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 禁用目标选择的过度优化

每个 VERA20K 构建都包含此 Phobos 功能。游戏规则、模式或地图在 `[General]` 段出现 `DisableOveroptimizationInTargeting`，或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开；键值（默认 no）再决定是否禁用该优化。开关关闭时，保留 gamemd 的优化。

gamemd 的环形扫描在搜索边界的 `radius/4` 或 `radius/2` 环上只要持有任意候选目标就会返回。因此单位会打脚下的敌人，而放过来得更远、威胁更大但站位更差的目标。这个键去掉该返回，让走线访问到边界的每一环。

```ini
[General]                              ; rulesmd.ini
DisableOveroptimizationInTargeting=no  ; 布尔，默认 no
```

Phobos 指出该优化对平均性能几乎没有影响——大多数目标选择调用根本找不到有效目标——但它确实会改变战斗表现。只有原生 `Greatest_Threat` 的环形走线存在这个提前返回：平面走线（Hunt、quarry 掩码、Phobos 自己的攻击脚本动作）没有可去掉的环带。

另有一项相关修正只要求开启 Phobos，不需要这个键。原版在 20 x 20 的地图分区里查找空中目标，距离较大时会漏掉搜索范围四角附近的一些分区。Phobos（钩子 `0x412B40`）会读取范围触及的每个分区，因此索敌和范围伤害不再漏掉那里的飞机。

## 原生位置

- `TechnoClass::Greatest_Threat @ 0x006F8DF0`，每一环之后：`MOV EAX,ECX` / `CDQ ; AND EDX,3 ; ADD EAX,EDX` / `SAR EAX,2`（`0x006F9AEE..0x006F9AFC`）算出 `radius/4`，`CMP EDI,EAX` / `JE 0x006F9B49` 在环号等于它时返回。紧接着是 `radius/2` 的同一比较（`0x006F9B01..0x006F9B0A`，`JZ 0x006F9B49`）。`0x006F9B49` 是该函数的公共出口（`POP EDI ; POP ESI ; MOV EAX,EBX`），因此走线带着已持有的候选目标停下。
- Phobos `Hooks.Targeting.cpp`，钩子 `0x006F9AF4`，长度 6，把第一个除法的符号处理（`CDQ ; AND EDX,3 ; ADD EAX,EDX`）替换为跳到 `0x006F9B1B`，位于两个比较之下，因此两者都不执行。
- 来源：`src/Ext/Techno/Hooks.Targeting.cpp`、`src/Ext/Rules/Body.cpp` 与 `src/Ext/Rules/Body.h`，作者 TaranDahl（航味麻酱）。

## VERA20K 的归属

- `rules/ruleset/general.rs`：`[General] DisableOveroptimizationInTargeting`。
- `rules/ruleset/config_hash.rs`：`phobos-disable-overoptimization-in-targeting-v1`，只在 Phobos 运行时参与摘要，因此没有 Phobos 却读到该键的对局仍保持原版摘要。
- `sim/combat/greatest_threat.rs`：`is_early_return_ring` 给出两个环号，`early_return` 控制该返回；开关关闭时走的正是原生路径。
