---
layout: default
title: "FireOnce 重置序列、充能炮塔间隔与飞机踢出乘客"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# FireOnce 重置序列、充能炮塔间隔与飞机踢出乘客

三个 Phobos 武器类型键，仅在 Phobos 于规则中启用时读取。

## FireOnce.ResetSequence

```ini
[SOMEWEAPON]
FireOnce.ResetSequence=true    ; 布尔值，默认 true
```

`FireOnce=true` 的武器开火后，原版会通过 `InfantryClass::Assign_Target`（`0x0051B1F0`）清空目标并重置步兵开火序列。设为 `FireOnce.ResetSequence=no` 后，目标仍照常清空，但开火序列还有剩余帧时会继续播放。

Phobos 的 `TechnoClass_FireAt_FireOnce` 钩子（`Ext/Techno/Hooks.Firing.cpp:899`，`0x006FF905`）位于 FireOnce 尾部的队伍分支内，仅对队伍中的步兵生效（`0x006FF8F1..0x006FF923`）。它在 `TeamClass::Assign_Mission_Target`（`0x006E9050`）之前设置 `InfantryExt::SkipTargetChangeResetSequence`。下一次空目标赋值在 `InfantryClass_AssignTarget_FireOnce`（`Ext/Techno/Hooks.Misc.cpp:884`，钩子 `0x0051B20E`，返回 `0x0051B255`）消费该标记：清除 `IsFiring` 和标记，跳过 `Do_Action`，继续执行清空目标链的逻辑。VERA20K 把该标记保存在 `InfantryMissionLeaf` 上，在 `fireat_tail` 设置、在 `infantry_target_change_action` 消费；只有标记为真时才进入世界哈希。

## ChargeTurret.Delays

```ini
[SOMEWEAPON]
ChargeTurret.Delays=10,20,30   ; 整数列表，单位游戏帧；默认空
```

对于 `IsChargeTurret=true` 的单位，原版充能炮塔动画倒计时使用武器的装填计时器（`ROF`、`Burst.Delays` 及加成系数）。`ChargeTurret.Delays=` 改为每次 Burst 发射单独取一个间隔：按从 0 开始的 Burst 槽位取值，列表不够长时取最后一项。显式写入的间隔是原始帧数，不受 ROF 加成系数影响。

`0` 或负数项与 Phobos 的 `SetChargeTurretDelay` 一致（`Ext/Techno/Hooks.Firing.cpp:997`，钩子 `0x006FE4A4`、`0x006FF29E`）：`ChargeTurretDelay` 保留武器的装填时长，且不启动或重启 `ChargeTurretTimer`。正数项会把该延迟写入 `ChargeTurretDelay`，并以它启动 `TechnoExt::ChargeTurretTimer`。随后 `TechnoClass_AI_ChargeTurret`（钩子 `0x006FA540`，Phobos `Ext/Techno/Hooks.cpp:225`）在 `HasStarted()` 为真时读取该计时器，否则回退到装填计时器；未启动且已停止/过期的计时器会被清除为停止状态。该计时器保存在 `TurretSelection` 中并随存档保存，旧存档读入时处于停止状态。

普通 FireAt 路径和 DiskLaser 路径都会传入自增后的 Burst 索引，因此 `ChargeTurret.Delays` 使用的槽位与 Phobos 的 `CurrentBurstIndex - 1` 一致（`Burst > 1` 时；否则为槽位 `0`）。

## KickOutPassengers

```ini
[General]
AircraftWeapon.KickOutPassengers=true   ; 布尔值，默认 true

[SOMEWEAPON]
KickOutPassengers=                      ; 布尔值，未设置时继承 [General]
```

默认情况下，带有乘客的飞机开火时会先投放乘客（`Drop_Payload @ 0x00415C60`）而不发射武器。将武器设为 `KickOutPassengers=no`（或武器未覆盖且全局设为 `no`）后，`AircraftClass::Fire_At`（`0x00415EE0`）会跳过 `0x00415EEE` 处的乘客分支，正常执行 `TechnoClass::FireAt`。

Phobos 的 `AircraftClass_Fire_KickOutPassengers`（`Ext/Aircraft/Hooks.cpp:455`，钩子 `0x00415EEE`，返回 `0x00415F08`）读取传入 `Fire_At` 的 `SelectWeapon(Target)` 索引对应武器。VERA20K 每次射击只选择一次武器，并把同一武器索引传给 `Fire_At` 的乘客分支读取对应武器值；武器或选择缺失、Phobos 关闭，或全局/默认值保持原样时，仍按原版投放乘客。`<none>` 可清除武器覆盖，使其重新继承 `[General] AircraftWeapon.KickOutPassengers`。

## 多人游戏

`FireOnce.ResetSequence` 与 `KickOutPassengers` 会在 Phobos 开启时影响对局，因此非默认的有效值会进入模拟配置摘要（`phobos-weapon-fireonce-reset-sequence-v1`、`phobos-aircraft-weapon-kick-out-passengers-v1`）。`ChargeTurret.Delays` 只影响充能炮塔动画间隔，与其他纯视觉设置一样不进入多人规则摘要。Phobos 关闭或只有原版值时，不写入任何标签或字节。

## VERA20K 中的归属

- `rules/weapon_type.rs`：三个武器类型字段、Phobos 读取器与有效值访问器。
- `rules/ruleset/general.rs`：`aircraft_weapon_kick_out_passengers`。
- `rules/ruleset/config_hash.rs`：两个多人规则摘要块。
- `sim/combat/world_fire.rs`：`fireat_tail` 设置 FireOnce 标记；两条装填路径传入充能炮塔间隔和 Burst 槽位。
- `sim/game_entity/gunner.rs`：`TurretSelection.charge_turret_timer`、`rearm_after_fire`、`update_charge_turret` 与 `charge_turret_rests`。
- `sim/mission/leaf.rs`、`sim/movement/infantry_action.rs`、`sim/mission/concrete_effects.rs`：FireOnce 标记与空目标跳过逻辑。
- `sim/aircraft/fire_at.rs`、`sim/combat/aircraft_release.rs`：乘客投放开关与武器查找。

## 残余差异

- FireOnce 钩子仅对处于队伍中的步兵生效（对应原版队伍分支）；不在队伍中的步兵仍按原版重置序列。
- `ChargeTurret.Delays` 只影响充能炮塔动画与计时，不改变武器装填、弹药或伤害。
- 缺少 `charge_turret_timer` 的旧存档会将其默认为停止状态，这同时也是原版行为。