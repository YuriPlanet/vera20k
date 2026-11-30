---
layout: default
title: "可选的 Phobos 语义运动别名"
lang: zh-CN
---

# 可选的 Phobos 语义运动别名 <a id="optional-phobos-semantic-locomotor-aliases"></a>

[English](../phobos-locomotor-aliases.md) · **简体中文** · [Deutsch](../de/phobos-locomotor-aliases.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 构建，让`Locomotor=` 用文字而不是大括号 CLSID 命名运动类。

```ini
[TANK]                         ; rulesmd.ini / artmd.ini type sections
Locomotor=Drive                ; instead of {4A58CF27-E899-11EC-B909-0800200C9A66}
```

别名是一个不带前导 `{` 的值，不区分大小写地匹配 ASCII，在每个 TechnoType 和 WarheadType 读取使用的共享解析器中（Phobos `Utilities/TemplateDef.h`、`read<CLSID>`）：

|别名 |运动类|
| --- | --- |
| `Drive` | 标准地面车辆（地面移动基线） |
| `Mech` | 地面运动逐渐转向和单元中心台阶 |
| `Walk` | 步兵地面运动 |
| `Hover` | 悬停车辆（机器人坦克、悬停多管火箭炮） |
| `Rocket` | 衍生导弹（V3、无畏舰） |
| `Fly` | 真正的飞机（鹞式） |
| `Teleport` | 计时机芯（即时搬迁） |
| `Jumpjet` | 跳跃式喷气机悬停飞行（Rocketeer，基洛夫），而不是`Fly` |
| `Ship` | 海军舰艇 |
| `Tunnel` | 地下运动 (`TunnelLocomotionClass`, [ares-subterranean.md](ares-subterranean.md)) |

带括号的 CLSID 保持不变，并且带括号的值永远不会被视为别名。 DropPod 没有 VERA 移动类型，因此它的别名和 CLSID 都解析为空。 `Chrono` 不是别名；它保留 Teleport 构造函数种子。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/locomotor_type.rs`：`kind_from_clsid` 首先尝试CLSID 表，然后在`phobos` 功能下尝试`kind_from_alias`。 TechnoType 和 Warhead 读取共享该解析器，因此双方都接受相同的拼写。

不具备此功能的构建仅读取 CLSID 表，与以前一样。
