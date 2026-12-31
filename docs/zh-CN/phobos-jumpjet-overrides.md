---
layout: default
title: "Phobos 弹头覆盖目标 Jumpjet 属性"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 弹头覆盖目标 Jumpjet 属性

每个 VERA20K 构建（包括发布构建）都包含此 Phobos 功能。只要规则中出现下列任意
键，或设置了 `[General] Phobos=yes`，本局游戏的 Phobos 开关即打开。开关关闭时
（包括 `[General] Phobos=no`），这些键会被忽略，被拖拽的目标保留自己的
Jumpjet 属性。

为类似磁电坦克的弹头设置 `IsLocomotor=yes`，且 `Locomotor=` 为 `Jumpjet`
（或其 GUID `{92612C46-F71F-11D1-AC9F-006008055BB5}`）时，可以覆盖该弹头
安装给拖拽目标的 Jumpjet 参数。

```ini
[SOMEWARHEAD]                       ; [Warheads] 条目
IsLocomotor=yes
Locomotor=Jumpjet
JumpjetTurnRate=                    ; 整数，默认继承目标类型
JumpjetSpeed=                       ; 整数，默认继承目标类型
JumpjetClimb=                       ; 浮点数，默认继承目标类型
JumpjetCrash=                       ; 浮点数，默认继承目标类型
JumpjetHeight=                      ; 整数，单位 lepton，默认继承目标类型
JumpjetAccel=                       ; 浮点数，默认继承目标类型
JumpjetWobbles=                     ; 浮点数，默认继承目标类型
JumpjetNoWobbles=                   ; 布尔值，默认继承目标类型
JumpjetDeviation=                   ; 整数，单位 lepton，默认继承目标类型
```

## 解析与优先级

- 每个键都是 Phobos `Nullable`：键缺失或读取失败时保留之前的值；`<default>`、
  `none` 或 `<none>` 会清除覆盖，改为继承目标 `[TechnoType]` 的 Jumpjet 参数。
- 这些键按有序的 Rules 逐层读取并保留状态，对应
  `WarheadTypeExt::LoadFromINIFile`（`src/Ext/WarheadType/Body.cpp`）。后续
  层如果省略该键或写入无效值，不会抹掉之前有效层的值。
- `JumpjetTurnRate`、`JumpjetSpeed`、`JumpjetHeight`、`JumpjetDeviation`
  按整数读取；`JumpjetClimb`、`JumpjetCrash`、`JumpjetAccel`、
  `JumpjetWobbles` 按双精度读取后存为最接近的 `f32`；
  `JumpjetNoWobbles` 按布尔值读取。
- 任意一个键都能自行打开 Phobos 开关。

## 运行时效果

- `IsLocomotor` 弹头给载具或飞机安装 Jumpjet 移动器时，解析出的覆盖值替换
  目标 Jumpjet 参数中的对应字段；未设置的字段保留目标类型自己的值。该钩子
  覆盖全部 9 个字段，包括 `NoWobbles` 与 `Deviation`
  （`src/Ext/Unit/Hooks.Jumpjet.cpp`）。
- 磁电坦克的目标一旦改变（改换目标、停止命令或失去目标），被吊起的载具会立即
  落下。
- `JumpjetHeight` 的单位为 lepton。低于格子高度（208 lepton）的值会在
  Jumpjet 飞行参数链接时被限制到 208，此覆盖值同样受该下限约束。
- `Crashable=yes` 的载具（例如落地的夜鹰或攻城直升机）在被磁电坦克吊住时
  被摧毁，会坠毁并消失。Phobos 关闭时，它会以零生命值落地并一直留在地图上。
- 只有实际安装的移动器是 Jumpjet 时才应用这些覆盖；其他移动器类型忽略
  这些 Jumpjet 键。
- 磁电坦克放下悬浮载具时，它是否悬浮取决于落地时是否处于启用状态。吊起期间
  失去或恢复机器人控制中心的机器人坦克，不再保留被吊起之前的状态。
- Phobos 关闭时覆盖会被清空，继续使用目标类型原本的 Jumpjet 数值。
- Phobos 开启时，正在转向的载具被吊起后按 `JumpjetTurnRate` 转完（钩子
  `0x0054AE44`）；落地后恢复自己的 `ROT`（`0x0054DAC4`）。没有 Phobos 时始终按
  `ROT` 转。

## VERA20K 中的归属

- `src/rules/jumpjet_params.rs`：`JumpjetOverride` 读取 9 个键，并把已设置
  的值覆盖到目标的 `JumpjetParams` 上。
- `src/rules/native_processing/`：`ProcessedType::warhead_jumpjet` 在有序
  Rules 层之间保留读取结果。
- `src/rules/warhead_type.rs` 与 `src/rules/ruleset/loading.rs`：投影保留的
  覆盖值，并在 Phobos 开关关闭时清空。
- `src/sim/locomotor_lift.rs` 与 `src/sim/combat/world_receiver.rs`：安装
  Jumpjet 移动器时应用覆盖，随后由飞行参数链接统一限制高度下限。
- `src/rules/ruleset/config_hash.rs`：
  `phobos-warhead-jumpjet-override-v1` 在 Phobos 开启时把非默认覆盖计入
  规则摘要。
- 存档迁移：`ProcessedType::warhead_jumpjet` 默认为 9 个未设置覆盖，旧存档
  转换后各目标类型继续继承自身 Jumpjet 参数。