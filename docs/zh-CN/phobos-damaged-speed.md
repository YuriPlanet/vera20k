---
layout: default
title: "可选的 Phobos 残血减速"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 残血减速

VERA20K 移植了 Phobos 的全局与按类型 `DamagedSpeed`。它替换 Drive 和 Ship 在完成地形、坡度阶段后，对处于 `[AudioVisual] ConditionYellow` 或以下的移动单位硬编码的 `0.75` 系数。所有构建都包含该代码，运行时 Phobos 开关决定这些键是否生效。

```ini
[General]                       ; rulesmd.ini
DamagedSpeed=0.75               ; 浮点，默认 0.75，最大 1.0

[VehicleTypes]
0=MTNK

[MTNK]                          ; rulesmd.ini，可选覆盖
DamagedSpeed=0.75               ; 浮点；缺省时继承 [General]
```

原版判定是包含边界的：血量正好等于 `ConditionYellow`（零售值 `50%`）的单位已经获得该系数。大于 `1.0` 的值会被钳制到 `1.0`，因此此设置不能让残血单位比未受伤时更快。非有限值会被拒绝并保留 `0.75`；负的有限值会保留，因为 Phobos 本身没有下限。

`DamagedSpeed` 只是乘数。它不改变血量判定、地形或坡度阶段，也不改变 Drive/Ship 的加速与刹车模型。没有该键时默认值仍是 `0.75`，所以结果与原版一致。

## 生效范围

只有 Drive 和 Ship 移动路径会进入残血减速阶段。步兵、飞机、悬浮和其他移动方式不会使用该值。Phobos 把按类型键放在 `UnitTypeExt` 上，因此只有 `[VehicleTypes]` 段会读取它；在其它类型段重复该键会被忽略，也不会因此开启 Phobos。

该乘数是对请求速度的最后一次运算，后面没有合并的 `1.0` 钳制，所以下坡时请求值仍可能高于 `1.0`，与原版 `fmul` 的行为一致。但车辆不会因此比平地全速更快：原版写入函数会先把实际使用的比例封顶为 `1.0`，再计算这一步的位移。

## 原生挂钩

Phobos 在两个移动类中都挂钩了原版的残血乘数：

| 移动方式 | 挂钩 | 替换内容 |
| --- | --- | --- |
| Drive | `0x004B3DF0` | 原版 `fmul` 及其 `0.75` 操作数，随后从 `0x004B3DF6` 继续 |
| Ship | `0x006A343F` | 同一个原生乘法，六个字节后继续 |

挂钩读取关联 `UnitExt` 的 `Nullable<double>`，缺省时回退到 `RulesExt::Global()->DamagedSpeed`。Phobos 在 `RulesExt::LoadFromINIFile`（`RulesClass_Addition`，`0x668BF0`）中读取全局值，因此每次规则追加都可以替换前一个标量；构造默认值为 `0.75`。类型读取使用与 Phobos 相同的 binary32 `Parser<double>` 行为，因此写出的 `0.4` 会从 `0.4f32` 拓宽，而不是按 binary64 字面量解析。

## VERA20K 的实现位置

- `rules/native_processing` 保持规则层顺序。`ObjectType::read` 通过 `phobos_read` 和 `read_phobos_nullable_double` 读取 `DamagedSpeed`；`GeneralRules::damaged_speed` 通过同一标量读取器读取 `[General]`。任意一个键单独出现都会把游戏标记为 Phobos。
- `rules/ruleset/general.rs` 持有全局值（默认 `0.75`）；`rules/object_type.rs` 持有可空的类型值。两者都经过 `rules/phobos_damaged_speed.rs`，由后者应用 `1.0` 上限。
- `rules/ruleset/country_side.rs` 解析有效乘数：`RuleSet::damaged_speed_for` 依次返回类型值、全局值、原版 `0.75`；Phobos 关闭时始终返回原版 `0.75`。
- `sim/movement/track_speed.rs` 和 `sim/movement/track_fresh.rs` 把解析后的值带入新轨目标计算；`sim/pathfinding/terrain_speed.rs` 在地形与坡度之后应用它，Drive 与 Ship 共用同一个实现。
- `rules/ruleset/config_hash.rs` 包含全局值和任意按类型覆盖，因此多人房间不能混用不同答案。
- 测试覆盖规则查找、Phobos 关闭路径、上限钳制，以及带类型覆盖和全局回退的新 Drive 目标。

## 残余差异

- Phobos 在每次 `RulesClass_Addition` 时读取全局标量，并在类型被读取时读取类型值。VERA20K 按分层规则模型读取模式层和地图层之后的最终规则。后续层设置的值在两边都会生效；仅重复或省略该键的层会保留有效标量。剩余差异在于层重放本身，而不是游戏公式。
- 按类型键只在 `[VehicleTypes]` 段读取，与 Phobos 的 `UnitTypeExt` 一致；其它类型即使共享文件重复该键也保持未设置。只有 Drive 和 Ship 移动会消费该值，因此规则读取器保持统一，也不会增加模拟状态。
- 非有限值不是 Phobos 文档中的输入。VERA20K 拒绝它们并保留 `0.75`，避免外部数据把非有限乘数送进确定性移动链。
