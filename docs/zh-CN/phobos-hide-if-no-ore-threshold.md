---
layout: default
title: "可选的Phobos矿石阶段动画隐藏"
lang: zh-CN
---

# 可选的Phobos矿石阶段动画隐藏 <a id="optional-phobos-ore-stage-animation-hiding"></a>

[English](../phobos-hide-if-no-ore-threshold.md) · **简体中文** · [Deutsch](../de/phobos-hide-if-no-ore-threshold.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，以读取 `Animations` 条目上的 Phobos `AnimTypeExt` 的 `HideIfNoOre.Threshold=`。默认构建保留原始测试：只要其单元格根本没有资源值，动画就会隐藏。

在`artmd.ini`中：

```ini
[TWNK1]                            ; AnimType
HideIfNoOre=true                   ; boolean, the stock gate
HideIfNoOre.Threshold=0            ; integer
```

`AnimTypeExt::LoadFromINI` 将密钥读取为构造函数默认值 0 的 `Valueable<int>`，因此不存在或不可解析的值会保留早期规则层设置的内容。

`AnimClass::AI @ 0x00423AC0` 在每次访问时从其存储的 `Location` (`+0x9C`) 重写动画的隐藏字节 (`+0x19D`)：原始版本在 `CellClass::Get_Tiberium_Value @ 0x00485020` 为零时立即将其设置，而 Phobos 的 `AnimClass_AI_Early @ 0x423B95` 则用 `value <= abs(HideIfNoOre.Threshold)` 替换该等式。绝对值是在使用时获取的，而不是在读取时获取的，因此`-60` 和`60` 的行为相似； `INT_MIN` 的本机 `abs` 溢出，并且 VERA 保持相同的补码结果。只有绘图被抑制——动画自己的人工智能、伤害和预告片工作仍在继续，就像在库存门下一样。

因为 `Get_Tiberium_Value` 是 `TiberiumClass::Value * (OverlayData + 1)`，阈值是信用值，而不是密度：对于零售 `Riparius Value=25`，`60` 阈值隐藏密度 0 和 1（25 和 50）上的动画，并保持从密度 2（75）向上绘制。这就是标签存在的目的“隐藏直到矿石足够远”。具有负 `Value=` 的自定义类型会在每个密度下隐藏，因为其像元值始终等于或低于阈值。

此功能不会加载 Phobos DLL 或建立完整的 mod 兼容性。
