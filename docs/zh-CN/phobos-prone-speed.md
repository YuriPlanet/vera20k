---
layout: default
title: "可选的 Phobos 匍匐移动速度"
lang: zh-CN
---

# 可选的 Phobos 匍匐移动速度

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，`InfantryClass::GetMovementSpeed` 里两处硬编码的匍匐速度系数就换成可配置的。

```ini
[General]                     ; rulesmd.ini
ProneSpeed.Crawls=            ; double, default 0.67
ProneSpeed.NoCrawls=          ; double, default 1.5

[INFANTRYTYPE]                ; an [InfantryTypes] entry
ProneSpeed=                   ; double，默认取 [General] 中 Crawls= 选中的值
```

全局键按该类型的 `Crawls=` 美术标志来决定用哪个系数；InfantryType 上的键若存在，则同时覆盖这两者。

## 原生位置

`InfantryClass::GetMovementSpeed @ 0x00521D80` 先读俯卧标志字节（`InfantryClass+0x6DB`，`0x00521D8A`），再按类型的 `Crawls=` 字节分支（`Type+0xEBD`，`0x00521D9A`）：

| 分支 | 原版算术 | 原生范围 |
| --- | --- | --- |
| `Crawls=yes` | `speed - speed / 3` | `0x00521DA4..0x00521DBB` |
| `Crawls=no` | `speed + speed / 2` | `0x00521DBC..0x00521DC3` |

Phobos 的 `InfantryClass_CurrentSpeed_ProneSpeed` 钩子（`0x00521D94`，六个字节，`src/Ext/Techno/Hooks.cpp`）把这处类型读取换成

```cpp
pTypeExt->ProneSpeed.Get(pType->Crawls ? RulesExt::Global()->ProneSpeed_Crawls
                                       : RulesExt::Global()->ProneSpeed_NoCrawls)
```

再经 `0x00521DC5` 的公共收尾段返回 `static_cast<int>(static_cast<double>(currentSpeed) * multiplier)`。这个乘积就是普通的 IEEE 双精度值向零截断。默认的 1.5 在任何速度下都等于原版的 `speed + speed / 2`，但 0.67 **不等于** `speed - speed / 3`：速度为 10 个 lepton 时，匍匐的步兵在这里走 6、在那里走 7；速度为 1 个 lepton 时走 0 而不是 1。

## VERA20K 的归属

- `rules/ruleset.rs` — `GeneralRules::prone_speed_crawls` / `prone_speed_no_crawls`，以及 `RuleSet::prone_speed_for`：先解析类型上的值，再回落到按标志选中的全局值。
- `rules/object_type.rs` — `ObjectType::prone_speed`，只对 `[InfantryTypes]` 段读取，与 `InfantryTypeExt` 一致。
- `sim/infantry.rs` — `apply_prone_speed` 接收解析好的系数；为 `None` 时逐字节保留原版的整数分支。
- `sim/movement/walk_step.rs` — 在支付一步 foot 移动处应用它；`sim/movement/movement_tick.rs` 则对每个匍匐步兵、从 `Crawls=` 字节所用的同一个 `is_prone_for_damage` 门控出发，解析一次。

## 残留

- 系数应用在 VERA20K 支付一步 foot 移动的地方，而不是放在单一的原生 `GetMovementSpeed` 移植里；凡是要问匍匐步兵步速的调用方都能看到配置值，但只是读取类型速度、并不走路的调用方看不到。
- 非正速度原样返回，保留既有的原版分支防护；Phobos 的钩子本身则会把它们乘上系数。
- 速度以整数个 lepton 计，与原生的 `int` 当前速度一致。
