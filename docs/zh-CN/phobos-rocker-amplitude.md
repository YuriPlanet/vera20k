---
layout: default
title: "Phobos 自定义掀翻幅度"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 自定义掀翻幅度

每个 VERA20K 构建都包含此 Phobos 功能。弹头上出现掀翻幅度键，或设置 `[General] Phobos=yes`，都会打开本局的 Phobos 开关。开关关闭时，范围掀翻沿用 gamemd 原版由武器伤害计算的方式，新键不会生效。

```ini
[General]                          ; rulesmd.ini
Phobos=yes                         ; 可选的开关开启项

[SOMEWARHEAD]                      ; a [Warheads] entry
Rocker=yes
Rocker.AmplitudeMultiplier=1.0     ; double，默认 1.0
Rocker.AmplitudeOverride=          ; 可空整数；未设置时使用武器伤害
```

`Rocker.AmplitudeMultiplier` 是 Phobos 的 `Valueable<double>`：缺失时为 1.0，支持 `%` 写法（`50%` = 0.5），解析时会先收窄到 binary32 再扩宽为 hook 使用的 double。无效或空值读取会保留之前的值。`Rocker.AmplitudeOverride` 是 `Nullable<int>`：设置后会替代传入范围掀翻的武器伤害；`<default>`、`none` 和 `<none>` 会清除它，缺失、空值或无效读取保留之前的值（默认未设置）。两者同时设置时都会生效。

打开 Phobos 后，Phobos 用下面的计算替换原版的 `fild` + `fmul 0.01`：

```text
rocker = (Rocker.AmplitudeOverride 或 damage) * (0.01 * Rocker.AmplitudeMultiplier)
```

计算使用 binary64 运算，并在原版 `fcom 4.0` 比较前加载到 x87。原版的 4.0 上限仍会在覆盖值和倍率生效后限制结果，较大的值会被钳制为 4.0；负的幅度保持为负，随后被现有的 `> 0.2` 门槛拒绝。Phobos 关闭时，原版 x87 chop53 路径保持不变。

## 原生位置

- gamemd `MapClass_DamageArea_Rocker`（`0x00489B49..0x00489B81`）：`fild dword ptr [esp+0x24]` 和 `fmul qword ptr [0x7E3808]`（0.01）是被 hook 替换的 10 字节；`0x00489B53` 是 `fcom qword ptr [0x7E3CC8]`（4.0），后面接上限和存储分支。
- Phobos `src/Ext/WarheadType/Hooks.cpp:412-424`（`DEFINE_HOOK(0x489B49, MapClass_DamageArea_Rocker, 0xA)`，返回 `0x489B53`）负责覆盖值、倍率和 `_asm fld rocker`。
- Phobos `src/Ext/WarheadType/Body.cpp:210-211` 读取 `Rocker.AmplitudeMultiplier` 和 `Rocker.AmplitudeOverride`；`src/Ext/WarheadType/Body.h:59-60,346-347` 定义其类型和默认值。
- Phobos `src/Utilities/TemplateDef.h:1838-1841,1878-1892` 和 `src/Utilities/Parser.h` 给出 `Valueable<double>` 与 `Nullable<int>` 的解析规则。

## VERA20K 的归属

- `rules/warhead_type.rs`：两个弹头键，通过 Phobos 开关读取。
- `rules/ruleset/config_hash.rs`：非默认掀翻设置的 Phobos 专用摘要块；原版和关闭 Phobos 的局保持旧摘要，旧存档在此块加入前保持兼容。
- `sim/combat/area_rocker.rs`：`force` 应用 Phobos 的 binary64 公式，并保留原版上限和弱力度门槛；原版分支保持不变。