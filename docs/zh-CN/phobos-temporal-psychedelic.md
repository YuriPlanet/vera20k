---
layout: default
title: "Phobos Temporal 伤害与 Psychedelic 叠加"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Temporal 伤害与 Psychedelic 叠加

每个 VERA20K 构建都包含这些 Phobos 功能。出现下列键或设置 `[General] Phobos=yes` 会打开本局的 Phobos 开关。开关关闭时，Temporal 保持原版的链伤害，Psychedelic 直接覆盖计时器。

```ini
[General]                                  ; rulesmd.ini
Phobos=yes                                 ; 可选的开关开启项

[CombatDamage]                             ; 全局默认值
Temporal.ApplyVersus=no                    ; 默认 no
Temporal.ApplyMultiplier=no                ; 默认 no
Psychedelic.StackingMode=override          ; 默认 override

[SOMEWARHEAD]                              ; [Warheads] 中的条目
Temporal.ApplyVersus=                      ; 可空布尔；未设置继承全局
Temporal.ApplyMultiplier=                  ; 可空布尔；未设置继承全局
Damage.Deployed=1.0                        ; Phobos Valueable<double>，默认 1.0
Psychedelic=yes
Psychedelic.StackingMode=                  ; 可空枚举；未设置继承全局
```

## Temporal 弹头伤害

原版 `TemporalClass::Update`（`0x0071A84E`）会先加入头部武器自身的原始伤害，再以深度 1 对第一个辅助链节点调用 `SumChainDamage`（`0x0071AB10`）。Phobos 在该地址用函数跳转替换为循环，最多处理 50 个辅助链节点；头部武器自身的原始伤害不变。每个辅助节点使用自己的武器和目标：

- `Temporal.ApplyMultiplier`：先乘以该辅助节点当前的火力倍率，再除以目标当前装甲倍率（单位/国家/附加效果/等级装甲，包括 Phobos AttachEffect 装甲几率抽签）。装甲助手以 `realHit=false` 调用，因此不会添加 HitAnim 或启动计时器。
- `Temporal.ApplyVersus`：以距离 0 和目标装甲对应的 `Verses` 条目调用 `MapClass::GetTotalDamage`（`0x00489180`）。目标为步兵时，已部署步兵额外乘以 Phobos 的 `Damage.Deployed`（Ares 拥有键的 Phobos 本地 `Valueable<double>` 副本，默认 1.0），否则趴下步兵乘以原版 `ProneDamage`。
- 每个弹头的 `Temporal.ApplyVersus` / `Temporal.ApplyMultiplier` 会覆盖全局值；`<default>`、`none` 和 `<none>` 会清除它并恢复继承。`Temporal.ApplyVersus` 先以经过火力倍率缩放的值调用内核，再按 Phobos 的顺序乘上装甲倒数与 `ProneDamage`/`Damage.Deployed` 倍率，每一步整数转换都以原版 `ftol` 截断。

## 战斗要塞内超时空军团兵的光束距离

战斗要塞内的超时空军团兵在开启 Phobos 时，用 `ObjectClass::DistanceFrom`（`0x005F6440`）测量到目标的距离。原版 `TemporalClass::Update`（`0x0071A79D..0x0071A846`）使用双方 `GetCoords` 的三维距离，超过 `OpenToppedWarpDistance=` 格后松开光束。Phobos `src/Misc/Hooks.BugFixes.cpp` 中的 `DEFINE_HOOK(0x71A7BC, TemporalClass_Update_DistCheck, 0x6)`（返回 `0x71A82C`）将其替换为 `pThis->Owner->DistanceFrom(pTarget)`：忽略高度，目标为建筑时再减去 `(width + height) * 64` leptons，下限为 0。关闭 Phobos 时保持原版判定；徒步的超时空军团兵不走这条路径。

## Psychedelic 持续时间叠加

Phobos 的 `0x701D6B` hook 替换了原版写入 `BerzerkDurationLeft = damage` 的 6 字节。叠加方式将旧计时器与新的伤害值（内核整数单位）组合：

| `Psychedelic.StackingMode` | 结果 |
|---|---|
| `override` | 直接使用新值（默认；原版行为） |
| `setifzero` | 仅当旧计时器为 0 时使用新值 |
| `min` | 取旧值与新值较短者，下限为 0 |
| `max` | 取旧值与新值较长者 |
| `add` | 旧值 + 新值（饱和） |
| `subtract` | 旧值 - 新值，下限为 0（饱和） |
| `multiply` | 旧值 * 新值，限制在 0..i32::MAX |
| `divide` | 旧值 / 新值；新值为 0 时保持旧计时器不变 |

逐弹头键覆盖全局值，且仅对 `Psychedelic=yes` 的弹头生效。与 Phobos 一致，结果小于等于 0 时仍会写入计时器，但跳过激活尾部（`0x701D71..0x701DBA`）：不脱离队伍、不清除目标、不排入 Hunt。若目标已经处于狂暴状态且新计时器非正，激活标志保持不变，对应原版读到活跃标志后直接返回的分支。

## 原生位置

- gamemd `TemporalClass::Update` `0x0071A84E..0x0071A88A` 与 `TemporalClass::SumChainDamage` `0x0071AB10..0x0071AC30`（递归在深度 50 处停止）。Phobos `src/Ext/Techno/Hooks.cpp:2298-2379` 通过 `DEFINE_FUNCTION_JUMP(LJMP, 0x71AB10, ...)` 替换 `0x71AB10`；辅助节点的装甲与火力来自 `src/Ext/Techno/Body.cpp`，Temporal 全局键读取位于 `src/Ext/Rules/Body.cpp:591-592`，弹头键位于 `src/Ext/WarheadType/Body.cpp:212-213`，`Damage.Deployed` 位于 `src/Ext/WarheadType/Body.cpp:525`。
- gamemd `TemporalClass::Update` `0x0071A79D..0x0071A846` 用双方 `GetCoords` 的三维距离检查开顶运输的传送距离。Phobos `src/Misc/Hooks.BugFixes.cpp`（`DEFINE_HOOK(0x71A7BC, TemporalClass_Update_DistCheck, 0x6)`，返回 `0x71A82C`）将其替换为 `pThis->Owner->DistanceFrom(pTarget)`（`0x005F6440`）。
- gamemd Psychedelic 分支 `0x00701D64..0x00701DBA`：`0x701D64` 调用 `MapClass::GetTotalDamage`（`0x489180`），`0x701D69` 保存伤害，`0x701D6B` 写入 `BerzerkDurationLeft`，`0x701D71` 检查激活标志。Phobos `src/Ext/WarheadType/Hooks.cpp:692-711`（`DEFINE_HOOK(0x701D6B, TechnoClass_ReceiveDamage_Psychedelic, 0x6)`）负责叠加计算。
- `src/Utilities/EnumFunctions.cpp:119-158` 与 `src/Utilities/Enum.h:265` 定义叠加枚举和算术；Phobos 在 `src/Ext/WarheadType/Body.cpp:474` 和 `src/Ext/Rules/Body.cpp:559` 读取 `Psychedelic.StackingMode`。

## VERA20K 的归属

- `rules/phobos_psychedelic.rs`：叠加模式解析与算术。
- `rules/combat_damage.rs`、`rules/warhead_type.rs`、`rules/phobos_switch.rs`：新增键、全局默认值、弹头可空读取，以及隔离的共享 `Damage.Deployed` 读取。
- `rules/ruleset/config_hash.rs`：非默认 Temporal/Psychedelic 设置的 Phobos 专用摘要块；原版和关闭 Phobos 的局保持旧摘要。
- `sim/temporal.rs`：Phobos 辅助链 hook、由 `rules.phobos()` 控制的开顶光束距离（复用 `sim/combat/attack_target.rs` 的 `object_distance_to`）、辅助节点火力/装甲与 Verses/ProneDamage/Damage.Deployed 应用；原版分支保持不变。`sim/attach_effect/combat.rs` 增加 `realHit` 标志，`sim/combat/receiver_call.rs` 共享 `current_armor_multiplier`。
- `sim/combat/state.rs`、`sim/combat/receiver_health.rs` 和 `sim/combat/world_receiver.rs`：叠加状态转换、计时器写入，以及带门槛的狂暴激活/目标/Hunt 尾部。