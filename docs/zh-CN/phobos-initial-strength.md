---
layout: default
title: "可选 Phobos 初始生命值与克隆生命值"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 初始生命值与克隆生命值

科技类型可以从低于满值的 `Strength` 开始；从 `Cloning=yes` 建筑退出的步兵，
也可以按该步兵类型 `Strength` 的一个百分比随机开始。两个键都只在游戏启用
Phobos（`rules.phobos()`）时生效。

```ini
[TechnoType]                           ; rulesmd.ini，或地图自带的类型数据
InitialStrength=35                      ; 默认 Strength，每个到达的 pass 后钳制到 1..Strength

[BuildingType]
InitialStrength.Cloning=0.5             ; 单个百分比，默认 1.0
InitialStrength.Cloning=0.5, 1.0        ; 或两个值的范围，每个退出的步兵抽取一次
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `InitialStrength` | `Strength` | 由该科技类型构造出的对象初始生命值，在每个到达的 rules pass 后钳制到 `1..=Strength` |
| `InitialStrength.Cloning` | `1.0` | 从 `Cloning=yes` 建筑退出的步兵初始生命值占该步兵类型 `Strength` 的百分比（或两值范围） |

## 行为

`InitialStrength` 在四类科技类型的构造函数中替换初始生命值，对应 Phobos
`Ext/Techno/Hooks.cpp:354-378`。每个到达的 rules pass 都会用当时的 `Strength`
执行一次 `Math::clamp(value, 1, Strength)`（`Body.cpp:807-809`）。由于钳制后的
值会保留，后面的 pass 只提高 `Strength` 而未写 `InitialStrength` 时保持此前
钳制出的值；后面的 pass 降低 `Strength` 时会再次钳制；地图自行写入的生命值
百分比仍会在读图时覆盖它。对象的估算生命值也会与实际生命值相同。

`InitialStrength.Cloning` 只从建筑 section 读取（`Body.cpp:669`）。当
`Cloning=yes` 建筑在 `BuildingClass::ExitObject`（`0x443C81`）退出一个
`InfantryClass` 产品时，钩子计算百分比：单个值，或低值大于等于高值的范围，
直接使用低值且不抽随机数；否则先把两个百分比截断为百分位整数
（`static_cast<int>(value * 100)`），含端点抽一个整数，再除以 `100.0`。
随后按 `clamp(static_cast<int>(Strength * percentage), 1, Strength)` 计算并同时
写入实际与估算生命值（`Ext/Building/Hooks.cpp:87-104`、
`Utilities/GeneralUtils.cpp:66-72`）。钩子作用于从 `Cloning=yes` 建筑退出的
所有 `InfantryClass`（包括该建筑自身作为步兵工厂产出的主产品）；退出的载具
和建筑保持正常生命值。抽取发生在退出流程后续的随机数使用之前。

Phobos 的 `InitialStrength.Cloning` 使用 `PartialVector2D<double>` 解析：最多
两个逗号分隔值，遇到第一个无法解析的 token 就停止；单个 token 达到 128 字节
时，`sscanf_s("%[^,]")` 的 0x80 字节缓冲区同样容纳不下并停止扫描。只写一个
值时，旧的高位槽不参与计算（`values = 1`）。带百分号的 token（如 `50%`）
经过 Phobos 的 `f32` 百分比换算，因此可能和精确十进制存在与 Phobos 相同的
浮点舍入差异。

## VERA20K 的归属位置

- `rules/object_type.rs` 和 `rules/object_type/reader.rs`：
  `TechnoTypeExt::InitialStrength` 与 `BuildingTypeExt::InitialStrength_Cloning`
  字段，均经 `phobos_read`；后者仅建筑 section 读取。
- `rules/phobos_initial_strength.rs`、`rules/native_processing/pass_techno.rs`
  和 `rules/native_processing/processed_type.rs`：保留逐 pass 的
  `Strength`/`InitialStrength` 状态，在每个到达的 pass 后重新钳制。
- `rules/ruleset/loading.rs`：把保留的逐 pass `InitialStrength` 投影到
  `ObjectType`。
- `rules/ini_value.rs`：`PartialDoublePair` 与
  `read_phobos_partial_double_pair` 复现 Phobos 的两值解析和 `is_single`
  规则（`values < 2 || low >= high`），含 128 字节 token 上限。
- `sim/world/world_spawn/construction.rs` 和 `sim/world/world_spawn.rs`：
  运行时构造和地图放置共用的构造初始生命值归属。
- `sim/production/production_queue.rs`：
  `apply_phobos_cloned_initial_strength` 位于 `exit_produced_object` 的
  `0x443C81` 位置，在退出记账和后续随机数使用之前执行。
- `rules/ruleset/config_hash.rs`：非原版值的 `InitialStrength` 与
  `InitialStrength.Cloning` 进入多人模拟规则摘要；等于原版行为的值保持旧摘要。

## 兼容说明

- Phobos 在乘法后直接做 C++ `double` 到 `int` 的转换。VERA 使用同样的
  `f64` 运算以及 Rust 的向零截断、饱和转换：正常 INI 百分比完全一致，超出
  范围的自定义值会钳制，而不是触发原生未定义行为。
- 仅接入原生 `0x443C81` 的步兵退出建筑路径；从 `Cloning=yes` 建筑退出的载具
  不会被改写，与 Phobos 的 `InfantryClass` 判定一致。
- Phobos 用 CRT `strtod` 解析百分比 token，因此也接受 `nan`、`inf` 和
  十六进制浮点数；VERA 的十进制解析器会拒绝这些值并保留当前值，而不是把它们
  送入原生未定义的 `double` 到 `int` 转换。