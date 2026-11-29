---
layout: default
title: "可选的 Phobos 自定义聚集动画"
lang: zh-CN
---

# 可选的 Phobos 自定义聚集动画 <a id="optional-phobos-custom-gather-animations"></a>

[English](../phobos-harvester-gather-animations.md) · **简体中文** · [Deutsch](../de/phobos-harvester-gather-animations.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建，以读取`VehicleTypes` 条目上Phobos `UnitTypeExt` 的三个`OreGathering.*` 键。默认构建绘制文字`OREGATH.SHP`，每个面有 15 帧，与原始版本完全相同。

在`rulesmd.ini`中：

```ini
[HARV]                             ; VehicleType
OreGathering.Anims=                ; Animation list
OreGathering.FramesPerDir=15       ; integer list
OreGathering.Tiberiums=0           ; integer list, [Tiberiums] indices
```

`UnitTypeExt::LoadFromINI` 按顺序读取 UnitType 主体末尾的三个向量。当键存在时，每个 `ValueableVector::Read` 都会替换其整个列表，而当键不存在时，每个 `ValueableVector::Read` 都会保留它，因此后面的规则、模式或地图层要么完全交换列表，要么保留它。 `Anims=` 根据注册的 `AnimType` 数组解析每个逗号分隔的标记，并删除该数组不包含的标记； `Tiberiums=` 和`FramesPerDir=` 将每个标记扫描为`Parser<int>` 值并删除不转换的标记。

`UnitClass_DrawIt_OreGath @ 0x73D223` 替换`UnitClass::DrawIt @ 0x0073CEC0` 内聚集叠加层的绘制点。覆盖层出现在与原始门相同的门下——`Harvester=`类型，其收获闩锁升起，其运动机现在不移动，并且飞行中没有时间扭曲。然后：

- 收割机自己的单元格回答CellClass::GetContainedTiberiumIndex @ 0x00485010；没有资源的单元接受库存抽取；
- `OreGathering.Tiberiums=` 搜索该索引，空列表意味着每个资源的槽位 0；
- 该槽选择`OreGathering.Anims=`的动画图像和`OreGathering.FramesPerDir=`的计数，当相应列表为空时默认为`OREGATH.SHP`和15；
- 帧是`frames * facingRow + (Foot+0x538 + CurrentFrame) % frames`，与`0x0073D1E2..0x0073D273`处的原始计算相同的行和有符号余数，用`frames`代替文字15。

这些列表按索引并行，Phobos 不保持它们之间的长度关系：`Tiberiums=` 比动画向量后面的 `Anims=` 索引长，`FramesPerDir=` 比其自身索引后面的槽短。 VERA 为它的列表不包含的任何插槽保留库存图像和库存 15 帧，并且对于非正数的帧计数，本地 `%` 会出现故障。

精灵图集从规则中预加载已注册的 AnimType 身份，而不是从当前地图上的收割机中预加载。现有的动画图像所有者解析每种类型的加载形状，包括`Image=`、剧院文件名和保留的加载请求。该钩子选择原始 SHP 帧，因此即使图像超过 120 帧或有阴影，每个物理帧仍然可用。

聚集绘图使用`anim.pal`和单位的聚集点，而不使用AnimType的`XDrawOffset` / `YDrawOffset`；普通的 AnimClass 绘图保留其自己的位置和调色板上下文。 Phobos可以通过AnimTypeExt的调色板选择`CustomPalette=`；此处未实现单独的自定义动画调色板机制，因此编写的自定义调色板仍然是残留的。

残差（触发、效果、频率）：缺少并行列表槽或非正帧计数会保持上述库存回退；作者`CustomPalette=` 则保留`anim.pal`。只有自定义数据才能达到这些情况。

此功能不会加载 Phobos DLL 或建立完整的 mod 兼容性。
