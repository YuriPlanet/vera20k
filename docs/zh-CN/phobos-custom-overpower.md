---
layout: default
title: "自定义建筑过载充能逻辑"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义建筑过载充能逻辑

原版 gamemd 将 `Overpowerable=` 建筑的充能阈值写死：保留两名磁暴步兵可以绕过缺电停机，三名会切换到副武器；而阵营电力充足且建筑在线时，一名充能者就足以切换副武器。Phobos 把人数改成可配置的充能层数，并允许建筑类型分别设置两个阈值。

```ini
[BuildingType]                 ; rulesmd.ini 或地图中的类型数据
Overpower.KeepOnline=2         ; 缺电时仍保持运行的层数
Overpower.ChargeWeapon=1       ; 切换到副武器的层数

[Warhead]                      ; 副武器使用的弹头
ElectricAssaultLevel=1         ; 该弹头提供的层数
```

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `[BuildingType] Overpower.KeepOnline` | 2 | 绕过缺电停机的充能层数；负数表示永不绕过 |
| `[BuildingType] Overpower.ChargeWeapon` | 1 | 切换副武器的充能层数；负数表示永不切换 |
| `[Warhead] ElectricAssaultLevel` | 1 | 每个保留充能者当前副武器弹头提供的层数 |

每个充能者按其当前副武器（`GetWeapon(1)`）的弹头 `ElectricAssaultLevel` 累加，而不是每名步兵固定算一层。总层数达到 `Overpower.KeepOnline + Overpower.ChargeWeapon` 时切换副武器；阵营电力充足且建筑在线时，总层数达到 `Overpower.ChargeWeapon` 即可切换。`Overpower.ChargeWeapon < 0` 完全禁止切换；`Overpower.KeepOnline < 0` 则无论有多少充能者，缺电时都不能保持运行。Ares 的 `Battery.KeepOnline` 仍然优先，电池建筑照旧绕过缺电判定。

AI 采样会移除副武器不存在、没有弹头或弹头 `ElectricAssault=no` 的充能者；但缺电判定与 Phobos 在 `0x4555E4`/`0x45563B` 的钩子一样，只要副武器有弹头就读取其层数。VERA 中 `BuildingCharge::charge_levels` 负责 AI 的求和，`operational_charge_levels` 负责缺电判定；`tesla_charging::sample_tesla_charge` 与 `power_system::is_operational_for_output` 分别消费两者。AI 锁存钩子为 `BuildingClass_AI_UpdateOverpower @ 0x4400F9`。

`[General] Phobos=no` 时保留原版人数阈值并忽略这些键；没有 `Phobos=` 主开关时，这些键本身会打开 Phobos。没有这些键的零售数据仍与原版完全一致。
