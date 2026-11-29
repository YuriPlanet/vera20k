---
layout: default
title: "可选的Ares之家生存"
lang: zh-CN
---

# 可选的Ares之家生存 <a id="optional-ares-house-survival"></a>

[English](../ares-house-survival.md) · **简体中文** · [Deutsch](../de/ares-house-survival.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会运行此多人失败规则扩展。其他游戏保留零售三项`BaseUnit`总和以及原厂正常游戏专柜测试。未加载 Ares DLL。

```ini
[General]
BaseUnit=MCVA,MCVB,MCVC,MCVD

[IMPORTANTUNIT]
KeepAlive=yes

[DECORATION]
KeepAlive=no
```

正常注册示例类型。在玩 Ares 的游戏中，每个跟踪对象都会为其 House 保留的 KeepAlive 计数做出贡献。对于既不是 Insignificant 也不是 DontScore 的建筑物（包括类似单元的已部署建筑物），未设置的键默认为 true；其他类默认为 false。即使在排除的类型上，显式布尔值也会覆盖默认值。共享的 2048 字节读取器保留已到达的规则传递中丢失的、空的和无效的输入。 `none` 明确为 false； `<none>` 不会清除先前的值。

建造/破坏和所有权转让通过现有的 HouseTracking 所有者更新计数。 Limbo 本身并不能消除贡献。签名的计数器包装并在 Rust 保存/加载中幸存下来，而无需从幸存的对象中重建。构造函数绑定类型事实保留匹配的删除输入；在此选定的匹配路径中，生产类型是不可变的。对象保持活动状态时的实时类型突变或 INI 重读不在此范围内。快照 schema473 拒绝较旧的位置记录；现有的功能标头在模拟解码之前拒绝跨模式负载。

多人游戏门保留其零售活动、框架、失败和被动房屋排除。当 KeepAlive 不为零时，任一游戏模式都保持活动状态。否则：

- 短游戏扫描整个有序的`BaseUnit`列表；任何非零跟踪的 UnitType 计数就足够了。不添加计数。不确定的 MCV 仍然很重要。
- 正常游戏会分别检查活跃单位、步兵和飞机总数。总数非零的类必须包含一个处于困境之外的自有对象，或者一个分配有 ParasiteClass 的对象。 Health 和 BuildRefinery 不是大门。

`KeepAlive=no` 改变该对象的反贡献；它不会从`BaseUnit`中排除MCV，也不会从正常游戏扫描中排除移动物体。未满足的门使用现有的 Blowup_All 然后 MPlayer_Defeated 链。

[Native controls](../tools/spatial_oracle/ares_house_survival.md) 记录执行的 Ares3.0 读取器、跟踪、生存和保留字段流边界。 Rust 检查使用这些输出并分别执行普通构造、捕获、临时状态、删除、规则恢复和快照哈希。这些是有界组件和集成检查，而不是完整的 Ares、本机 SAV 格式或下游死亡/调度程序奇偶校验。
