---
layout: default
title: "自定义盖特降档逻辑"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义盖特降档逻辑

原版 `IsGattling=yes` 类型在降档时总是按 `RateDown` 直接扣减盖特值，没有停火
延迟、目标切换重置和低弹药覆盖。以下四个 TechnoType 键用于自定义降档过程。

```ini
[SOMETYPE]                         ; TechnoType，rulesmd.ini
RateDown.Delay=0                   ; 游戏帧整数，默认 0
RateDown.Reset=no                  ; 布尔值，默认 no
RateDown.Cover.Value=0             ; 盖特 RateDown 数值，默认 0
RateDown.Cover.AmmoBelow=-2        ; 弹药阈值，默认 -2
```

- `RateDown.Delay` 让停火后的盖特值在这么多游戏帧内暂不扣减。每次降档调用会
  累积本次的帧数；充能后的第一次降档需要先等满延迟，之后的降档立即生效。设为
  负数时两个降档钩子都跳过数值写入，但原生的阶段阈值检查仍会在每次调用时执行。
- `RateDown.Reset=yes` 在设置、切换或丢失目标时重置盖特值、阶段和延迟累积。
  重复设置同一个目标不会重置。若重置前阶段不为 0，会走原生
  `GattlingRateDown(0)` 路径，释放报告循环音效并执行钩子的延迟记账。
- 当类型的当前弹药小于等于 `RateDown.Cover.AmmoBelow`（`Ammo <= 阈值`）时，
  `RateDown.Cover.Value` 替代 `RateDown` 参与降档计算。覆盖值为 0 会直接把盖特
  值清零。无限弹药按 `-1` 表示，因此默认阈值 `-2` 会让无弹药类型继续使用原版
  速率。
- 盖特类型充能时会清零延迟累积和首次降档标记，与原生充能钩子一致；最近一次
  `RateDown.Reset` 的目标编号会保留。

这些键属于 TechnoType 规则键。任意一个键出现时，若游戏把 Phobos 开关留在
Auto 就会选中 Phobos；`[General] Phobos=no` 会保持原版降档路径并忽略运行时
数值。非默认值会计入多人规则摘要。

## 原生位置

- `TechnoTypeExt` 读取四个键，默认值分别为 `0`、`false`、`0`、`-2`
  （`src/Ext/TechnoType/Body.cpp`）。`TechnoExt` 初始化
  `AccumulatedGattlingValue = 0`、`ShouldUpdateGattlingValue = false`、
  `LastTargetID = 0xFFFFFFFF`（`src/Ext/Techno/Body.h`）。
- `TechnoClass_GattlingValueRateDown_GattlingRateDownDelay`（`0x70DE40`，
  `src/Ext/Techno/Hooks.Misc.cpp`）钩住建筑空闲 `DecreaseValue`：每次加一帧，
  首次降档前等待 `RateDown.Delay`，延迟到达后清零累积值，在低弹药时选用
  `Cover.Value`，并扣减 `rateDown * 剩余帧数`。
- `TechnoClass_GattlingRateDown_GattlingRateDownDelay`（`0x70E01E`）钩住
  `UpdateGattlingStage`：累积调用传入的帧数；`ticks == 0` 或降档速率为 0 时
  清零盖特值，否则按相同的延迟与覆盖公式扣减。钩子之后仍执行原生阶段检查。
- `TechnoClass_GattlingRateUp_GattlingRateDownReset`（`0x70DE70`）在每次充能
  时清零延迟累积和首次降档标记。
- `TechnoExt::UpdateGattlingRateDownReset`
  （`src/Ext/Techno/Body.Update.cpp:633-654`）由 `SetTarget`（`0x6FCF3E`）和
  攻击移动的直接目标写入（`0x4DF3D3`、`0x4DF46A`、`0x4DF4A5`，
  `src/Ext/Techno/Hooks.cpp`）调用：目标缺失或编号变化时重置状态，旧阶段不为
  0 时调用 `GattlingRateDown(0)`。
- VERA 在 `src/rules/phobos_rate_down.rs` 中读取这些键，经
  `rules/object_type/reader.rs` 存入 `ObjectType::phobos_rate_down`。
  `GattlingState` 保存可存档的累积值、标记和最近目标编号；
  `src/sim/combat/gattling.rs` 与
  `src/sim/world/techno_ai/building_missions.rs` 仅在
  `RuleSet::phobos()` 为真时走 Phobos 更新路径。目标重置接入带表现的目标
  设置入口（包括伞降、时间、寄生、脱离、吸取器与超武等直接写入目标的调用方）
  和攻击移动的直接目标写入（`0x4DF3D3`、`0x4DF46A`、`0x4DF4A5`）。
  `rules/ruleset/config_hash/later_parts.rs` 把非默认值计入多人规则摘要；存档迁移把旧存档
  的累积值与标记补零、最近目标编号补 `0xFFFFFFFF`。地面 `Cell` 目标在 VERA 中没有
  AbstractClass `UniqueID`，使用最高位置 1 的格子身份键（真实格子的解析索引，或所有
  共享假格子共用的一个键）；因此重复写入同一格不再重置，换格或丢失目标仍会重置。

## 残留差异

- 存档保存的最近目标编号在对象目标是 VERA 的稳定原生唯一编号（地面 `Cell` 目标则是
  带标记的格子键）；旧存档从 `0xFFFFFFFF` 开始，因此读档后的第一次 `RateDown.Reset`
  目标设置会像新建原生对象一样重置。