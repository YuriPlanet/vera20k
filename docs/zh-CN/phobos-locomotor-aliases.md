---
layout: default
title: "可选的 Phobos 语义移动器别名"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 语义移动器别名

用 `Locomotor=` 时可以用文字命名移动类，而不必写花括号 CLSID。这个 Phobos
特性已在每个构建中移植：语义别名本身就是一个 Phobos 输入，因此在默认的
Auto 设置下会为整局打开 Phobos；带花括号的 CLSID 仍按原版处理，不会打开
Phobos。`[General] Phobos=no` 或玩家的 Phobos 设置 Off 会让别名保持休眠，
类型仍使用构造函数的 Teleport 种子。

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

- `rules/locomotor_type.rs`：`kind_from_clsid` 先查 CLSID 表，再在**每个构建**里走
  `kind_from_alias`。TechnoType 与 WarheadType 的读取共用这个解析器，因此两边接受
  同样的写法并记录别名标记。
- `rules/phobos_switch.rs`：解析成功会记录合成的 `[Locomotor] Alias` 输入，使
  Auto 设置下的 Phobos 像收到其他 Phobos 输入一样打开。
- `rules/ruleset/loading.rs`：当玩家设置、`[General] Phobos=no` 或没有其他 Phobos
  输入使 Phobos 保持关闭时，由这里把别名选中的类型恢复为构造函数的 Teleport
  种子。带花括号的 CLSID 从不带这个标记，保留原值。
- `src/rules/locomotor_type.rs`、`src/rules/extension_switch_tests.rs`：回归测试覆盖
  别名拼写、带花括号 CLSID、合成 Phobos 输入、WarheadType 解析以及两种主开关
  关闭的情况。

Phobos 关闭时仍会解析别名，但由这里把类型恢复为构造种子；原版数据不含
别名，解析结果与以前完全一致。
