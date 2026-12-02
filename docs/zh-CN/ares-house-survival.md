---
layout: default
title: "可选的 Ares 阵营存续"
lang: zh-CN
---

# 可选的 Ares 阵营存续

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏启用 Ares（[Ares](ares.md)）时，每个构建都会运行这条多人失败规则扩展。其他游戏保留原版三项目的 `BaseUnit` 求和，以及普通对局原有的计数判定。本功能不加载 Ares DLL。

```ini
[General]
BaseUnit=MCVA,MCVB,MCVC,MCVD

[IMPORTANTUNIT]
KeepAlive=yes

[DECORATION]
KeepAlive=no
```

示例类型按常规方式注册即可。在启用 Ares 的对局中，每个被跟踪对象都计入其所属阵营的 KeepAlive 计数。键未设置时：既非 Insignificant 也非 DontScore 的建筑默认为真，包括像单位那样展开的建筑；其他类别默认为假。显式给出的布尔值即使在被排除的类型上也会覆盖该默认。共用的 2048 字节读取器在已执行过的各趟规则读取中，对缺失、空值和非法输入都保留原值。`none` 是显式的假；`<none>` 则不会清除先前的值。

建造、摧毁与所有权转移通过既有的 HouseTracking 所有者更新计数。仅仅进入 Limbo 不会撤销这份贡献。有符号计数器会回绕，并且在 Rust 存档/读档后依然保留，不会从存活对象重建。构造函数绑定的类型事实会保留对应的移除输入；在这条选定的对局路径上，生产出来的类型是不可变的。对象存活期间改动类型或重读 INI，不在本功能的覆盖范围内。快照 schema473 会拒收较旧的位置化记录；既有的能力头会在 Simulation 解码之前拒绝跨模式载入。

多人门控保留原版对战役、帧数、已失败与被动阵营的排除。此后，只要 KeepAlive 非零，两种对局模式下该阵营都算存活。否则：

- 短局扫描整个有序的 `BaseUnit` 列表；任何一项被跟踪的 UnitType 计数非零即可，各项计数不相加。处于 Limbo 的 MCV 仍然计入。
- 普通对局分别检查存活的 Unit、Infantry 与 Aircraft 总数。某一类总数非零时，其中必须有一个不在 Limbo 的自有对象，或一个已分配 ParasiteClass 的对象。生命值与 BuildRefinery 都不作门控。

`KeepAlive=no` 改变的是该对象对计数的贡献；它既不会把 MCV 从 `BaseUnit` 中排除，也不会把机动单位从普通对局的扫描中排除。门控未通过时，走既有的 Blowup_All 再 MPlayer_Defeated 链路。

[原生对照记录](../../tools/spatial_oracle/ares_house_survival.md) 记载了实际执行的 Ares3.0 读取器、跟踪、存续与保留字段流边界。Rust 侧的检查使用这些输出，并另行覆盖普通建造、占领、Limbo、删除、规则恢复与快照哈希。这些是有范围的组件检查与集成检查，并不等于完整的 Ares、原生 SAV 格式或下游死亡/调度一致性。
