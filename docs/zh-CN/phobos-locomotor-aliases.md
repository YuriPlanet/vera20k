---
layout: default
title: "可选的 Phobos 语义移动器别名"
lang: zh-CN
---

# 可选的 Phobos 语义移动器别名

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，`Locomotor=` 可以用文字命名移动类，而不必写花括号 CLSID。

```ini
[TANK]                         ; rulesmd.ini / artmd.ini 的类型段
Locomotor=Drive                ; 代替 {4A58CF27-E899-11EC-B909-0800200C9A66}
```

别名是不带前导 `{` 的值，匹配时不区分 ASCII 大小写，走的是每个 TechnoType 与 WarheadType 读取共用的解析器（Phobos `Utilities/TemplateDef.h`、`read<CLSID>`）：

| 别名 | 移动类 |
| --- | --- |
| `Drive` | 标准地面车辆（地面移动的基准） |
| `Mech` | 逐格居中、逐渐转向的地面移动 |
| `Walk` | 步兵地面移动 |
| `Hover` | 悬浮车辆（机器人坦克、悬浮 MLRS） |
| `Rocket` | 生成的导弹（V3、无畏舰） |
| `Fly` | 真正的飞机（鹞式） |
| `Teleport` | 超时空移动（瞬间位移） |
| `Jumpjet` | 喷气机悬停飞行（火箭飞行兵、基洛夫），不是 `Fly` |
| `Ship` | 海军舰船 |
| `Tunnel` | 地下移动（`TunnelLocomotionClass`，[ares-subterranean.md](ares-subterranean.md)） |

带花括号的 CLSID 照旧可用，且带花括号的值永远不会被当作别名。DropPod 在 VERA 里没有对应的移动种类，其别名与 CLSID 都解析为空。`Chrono` 不是别名，仍沿用 Teleport 的构造种子。

## VERA20K 的归属

- `rules/locomotor_type.rs`：`kind_from_clsid` 先查 CLSID 表，再在 `phobos` 特性下走 `kind_from_alias`。TechnoType 与 Warhead 的读取共用这个解析器，因此两边接受同样的写法。

不具备该能力的构建只读 CLSID 表，与以前完全一致。
