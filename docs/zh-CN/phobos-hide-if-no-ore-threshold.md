---
layout: default
title: "可选的 Phobos 矿石阶段动画隐藏"
lang: zh-CN
---

# 可选的 Phobos 矿石阶段动画隐藏

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本功能在每个构建里都有。开启 Phobos 的游戏（选项里的 Phobos 设为 On、规则或地图里有 Phobos 键，或 `[General] Phobos=yes`）会把动画所在格的资源值与 Phobos `AnimTypeExt` 的 `HideIfNoOre.Threshold=` 比较；Phobos 关闭时保留原版判断，只有格子完全没有资源值时动画才隐藏。

在 `artmd.ini` 中：

```ini
[TWNK1]                            ; AnimType
HideIfNoOre=true                   ; 布尔值，原版开关
HideIfNoOre.Threshold=0            ; integer
```

`AnimTypeExt::LoadFromINI` 把该键读成构造函数默认值为 0 的 `Valueable<int>`，因此键不存在或无法解析时保持 0。每个构建都会读取它，开关只决定比较是否使用它。ART 的读取不会打开开关，所以只设置这一个 Phobos 键的 mod 需要用 `[General] Phobos=yes` 请求 Phobos。

`AnimClass::AI @ 0x00423AC0` 每次运行时都会按自己保存的 `Location`（`+0x9C`）重写动画的隐藏标志字节（`+0x19D`）：原版只要 `CellClass::Get_Tiberium_Value @ 0x00485020` 等于 0 就置上该标志，Phobos 的 `AnimClass_AI_Early @ 0x423B95` 把这条等值判断换成 `value <= abs(HideIfNoOre.Threshold)`。VERA 只在开关开启时做这个比较，否则仍按原版的等值判断。绝对值在用到时才取，不在读取时取，所以 `-60` 与 `60` 表现相同；原生 `abs` 对 `INT_MIN` 会溢出，VERA 保持同样的二进制补码结果。被抑制的只有绘制——动画自身的 AI、伤害与 trailer 部分照常运行，与原版门控下完全一样。

由于 `Get_Tiberium_Value` 等于 `TiberiumClass::Value * (OverlayData + 1)`，这个阈值是资源值而不是密度：在原版 `Riparius Value=25` 下，阈值 `60` 会让密度 0 和 1（25、50）上的动画隐藏，而从密度 2（75）起继续绘制。这正是该标签存在的用途——“矿石长到一定程度前先隐藏”。`Value=` 为负的自定义类型则在任何密度下都隐藏，因为此时格子值总是小于或等于阈值。

## 兼容说明

本功能不加载 Phobos DLL，也不建立完整的 mod 兼容性。
