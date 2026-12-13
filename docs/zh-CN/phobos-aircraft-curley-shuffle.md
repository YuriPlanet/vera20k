---
layout: default
title: "按飞行器类型设置 CurleyShuffle"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---
# 按飞行器类型设置 CurleyShuffle

原版用全局 `[General] CurleyShuffle` 决定战机是否在攻击间隙改变位置。Phobos
允许每个 `[AircraftTypes]` 条目单独覆盖这个答案；没有写该键的战机仍继承全局值。

```ini
[General]
CurleyShuffle=yes          ; rulesmd.ini，所有未设置类型的全局后备值

[AircraftType]
CurleyShuffle=no           ; 该类型不改变位置
```

| 键 | 默认 | 效果 |
| --- | --- | --- |
| `[General] CurleyShuffle` | `false` | 原版行为，也是所有 AircraftType 的后备值 |
| `[AircraftType] CurleyShuffle` | `[General]` 的值 | `yes`/`no` 覆盖该飞行器的全局答案 |

该类型键只从 `[AircraftTypes]` 读取；VehicleType 或 InfantryType 段里的同名键
会被忽略，也不会开启 Phobos。键缺失或写可空清除标记（`<default>`、`none`、
`<none>`）时继承全局值。`[General] Phobos=no` 时，即使类型写了该键也仍使用全局答案。

Phobos 在 `AircraftClass::Mission_Attack @ 0x00417FE0` 的四个全局读取点
`0x4183C3`、`0x418671`、`0x418733`、`0x418782` 安装钩子，读取
`AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`。
VERA 在 `rules::phobos_aircraft_curley_shuffle` 中解析同样的“类型优先、全局后备”
链，并通过 `StrikeFacts::curley_shuffle` 把同一个答案传给所有状态分支。
