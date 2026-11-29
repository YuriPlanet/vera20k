---
layout: default
title: "可选的 Phobos 俯卧移动速度"
lang: zh-CN
---

# 可选的 Phobos 俯卧移动速度 <a id="optional-phobos-prone-movement-speed"></a>

[English](../phobos-prone-speed.md) · **简体中文** · [Deutsch](../de/phobos-prone-speed.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建，以将`InfantryClass::GetMovementSpeed` 中的两个硬编码的倾向速度倍增器替换为可配置的倍增器。

```ini
[General]                     ; rulesmd.ini
ProneSpeed.Crawls=            ; double, default 0.67
ProneSpeed.NoCrawls=          ; double, default 1.5

[INFANTRYTYPE]                ; an [InfantryTypes] entry
ProneSpeed=                   ; double, default: the [General] value Crawls= selects
```

全局键通过类型的 `Crawls=` art 标志选择乘数； InfantryType 键（如果存在）会覆盖两者。

## 本机站点 <a id="native-site"></a>

`InfantryClass::GetMovementSpeed @ 0x00521D80` 读取易出现的字节 (`InfantryClass+0x6DB`, `0x00521D8A`)，然后在类型的 `Crawls=` 字节 (`Type+0xEBD`, `0x00521D9A`) 上分支：

|分公司|零售算术|原生范围 |
| --- | --- | --- |
| `Crawls=yes` | `speed - speed / 3` | `0x00521DA4..0x00521DBB` |
| `Crawls=no` | `speed + speed / 2` | `0x00521DBC..0x00521DC3` |

Phobos 的 `InfantryClass_CurrentSpeed_ProneSpeed` 钩子（`0x00521D94`，六个字节，`src/Ext/Techno/Hooks.cpp`）将读取的类型替换为

```cpp
pTypeExt->ProneSpeed.Get(pType->Crawls ? RulesExt::Global()->ProneSpeed_Crawls
                                       : RulesExt::Global()->ProneSpeed_NoCrawls)
```

并通过`0x00521DC5`处的共享尾声返回`static_cast<int>(static_cast<double>(currentSpeed) * multiplier)`。该乘积是一个简单的 IEEE 双精度截断为零的结果。默认的 1.5 与每种速度下的零售 `speed + speed / 2` 相匹配，但 0.67 不是** `speed - speed / 3`：在 10 个lepton时，爬行的人在这里移动 6，那里移动 7，而在 1 个lepton时，移动 0 而不是 1。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — `GeneralRules::prone_speed_crawls` / `prone_speed_no_crawls` 和`RuleSet::prone_speed_for`，首先解析类型值，然后解析标志选择的全局值。
- `rules/object_type.rs` — `ObjectType::prone_speed`，只读`[InfantryTypes]` 部分，如`InfantryTypeExt`。
- `sim/infantry.rs` — `apply_prone_speed` 取解析后的乘数； `None` 逐字节保存零售整数臂。
- `sim/movement/walk_step.rs` — 将其应用于支付脚步的地方，并且 `sim/movement/movement_tick.rs` 从爬行字节使用的同一个 `is_prone_for_damage` 门中为每个俯卧步兵解析一次。

## 残差 <a id="residuals"></a>

- 乘数应用于 VERA20K 支付一步的地方，而不是在单个本机 `GetMovementSpeed` 端口内；每个询问俯卧步兵步速的消费者都会看到配置的值，但不步行读取该类型速度的调用者却看不到。
- 非正速度返回不变，保持现有零售臂的警惕；钩子本身会使它们倍增。
- 速度是整个lepton，就像本地 `int` 当前速度一样。
