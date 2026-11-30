---
layout: default
title: "可选的Ares触发事件和动作"
lang: zh-CN
---

# 可选的Ares触发事件和动作 <a id="optional-ares-trigger-events-and-actions"></a>

[English](../ares-triggers.md) · **简体中文** · [Deutsch](../de/ares-triggers.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会运行这些。其他游戏保留库存触发器主体：始终满足 0..61 之外的事件类型，并且库存 TechTypeExists/DoesNotExist (60/61) 保持原样。

```ini
[Events]
WARP=1,77,2,3,ChronoSphere   ; a ChronoSphere fired within 5 cells of waypoint 3
LOST=1,85,0,1                ; this object was destroyed by House 1
FEW=1,82,2,2,HTNK            ; the Trigger's House owns at most 2 HTNK
[Actions]
POWER=1,146,11,0,0,0,0,0,200 ; House 0 (Value) gains 200 power (token 8)
```

这些端口遵循 Rust 旁边引用的已安装的 Ares 3.0 主体：TEventExt HasOccured `0x1004F7A0`（挂钩 `0x71E949`）、GetFlags `0x1004F6A0`（挂钩 `0x71F683`）、TActionExt 执行 `0x100396C0`（挂钩 `0x6DD8D7`）和 GetFlags `0x10039930`（挂钩 `0x6E3EE0`）。未加载 Ares DLL。

## 活动 <a id="events"></a>

在股票转换之前，Ares给出了自己的答案。没有人写入持久性标志或锁存器：库存 StateA (`0x71F950`) 在 59 以上为假，因此 Ares 的 Persistable 答案（钩子 `0x71F9C0`）永远不会到达锁存器。

|亲切 |相识于何时|提出者 |
| --- | --- | --- |
| 60, 61 | 60, 61至少存在指定类型的值 (60) 或不存在 (61) | 每一次逻辑民意调查 |
| 62..65 | 62..65该对象在 EMP 下是 (62, 63) 或不再是 (64, 65)； 63/65 按房屋价值 | EMP 所有者 |
| 66 | 66总是 | 35岁后聚光灯扫视 |
| 67..70 | 67..70司机被杀 (67, 68) 或车辆被盗 (69, 70)； 68/70 按房屋价值 | KillDriver，车辆盗窃 |
| 71, 72 | 71, 72物体被绑架； 72 by a Techno of House Value | 72绑架，关于被绑架者 |
| 73, 74 | 73, 74该物体绑架了某物； 74 的房屋价值（前业主） | 绑架，关于绑架者 |
| 75, 76 | 75, 76索引值类型的超级武器已激活 (75) 或停用 (76) | 业主的房子标签 |
| 77 | the named superweapon fired within 5 cells of waypoint Value | the owner's House Tags |
| 78 | 78 Trigger's House 对命名类型进行了逆向工程 | 众议院标签民意调查 |
| 79, 80 | 某些东西 (79) 或命名类型 (80) 被逆向工程 | 研磨机，在其标签上 |
| 81, 82 | 81, 82触发者之家拥有指定类型的至少 Value (81) 或最多 Value (82) | 众议院标签民意调查 |
| 83、84 | 该物体遭到攻击或摧毁； 84 按房屋价值 | 迄今为止该物体幸存下来的每一次损坏 |
| 85 | 85该物体被房屋价值摧毁 | 记录杀戮 |
| 86 | 86最多存在指定类型的值 | 每一次逻辑民意调查 |
| 87、88 | House Value 没有 KeepAlive 对象 (87) 或 KeepAlive 建筑物 (88) | 众议院标签民意调查 |

House Value 是 House 数组索引； 87/88 解决如下。类型名称匹配，不区分大小写 (TechnoTypeClass::Find `0x10007EA0`)；重要类型通过每个 House 的跟踪计数进行计数，Insignificant 或 DontScore 则通过其拥有的对象进行计数。 KeepAlive 建筑物是 HouseExt `+0x1C`，由房屋跟踪所有者与 KeepAlive 计数一起保存、保存和散列。

在没有攻击者的情况下，伤害也会提高 6 和 44，然后当物体存活时伤害会提高 84 和 83（钩子 `0x5F57B5`）。 RecordKill 与驱逐舰的 House 一起提高 85：对于 7 之前的单位（钩 `0x744745`），对于通过等级测试的其他类别（钩 `0x702DD6`），以及每个等级 4 之后的 House 源杀戮（钩 `0x7032B0`）。一旦普通发射完成，新的超级武器类型的发射就会提高 77，然后是 75 (SWTypeExt::Activate `0x10032020`)； Deactivate (`0x100325D0`) 在类型自身的 Deactivate 之后引发 76。

GetFlags 使 62..74、79、80、83 和 84 个附加对象事件、75..78、81、82、85、87 和 88 个 House Tag 事件以及 86 个 Logic Tag 事件。

## 房屋参数 <a id="house-parameters"></a>

HasOccured 的事件值查找（挂钩 `0x71ED01`、`0x71ED33`、`0x71F06C`、`0x71F1C9`、`0x71F1ED`）将 `<Player @ X>` 选择器作为起始槽的 House，将 8997 作为无 House；其他值保留在国家/地区。大多数事件结束的共享查找对于没有 House 的 Player@X 槽位返回 false（股票：true）。受到 House 攻击 (44) 首先将 Player@X 值转换为该 House 的索引（钩子 `0x71EE79`）。

## 行动 <a id="actions"></a>

- 146：House Value 名称（股票 House 选择器）获得 Value2（代币 8，参数类型 11）辅助权力。
- 147：每只脚的标签持有此触发器，活着，放置在 Limbo 之外，具有 CanKillDriver(1.0) 承认的实时发球手，将其发球手丢失给 House Value 名称，否则丢失给 `Special`；当任何脚符合条件时为真。
- 148：当播音员声​​音低于语音计数（三个股票标签加上`[EVATypes]`）时，播音员声音变为Value（至少-1）；客户应用它。
- 149：触发对象在存活时加入Value组。
- 92/93（激活/停用火焰风暴）升高或降低触发器房屋的火焰风暴（[ares-firestorm.md](ares-firestorm.md)）。
- 98（在随机路点播放声音）在每个定义的路点中进行选择，没有 400 上限，并且在没有定义时不绘制任何内容（`0x10039B60`，钩 `0x6E1780`）。

147 和 149 是附加对象动作。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `sim/trigger_runtime_ares.rs`：HasOccured、TechTypeExists、Ares 提出条目和操作； `sim/trigger_runtime.rs` 首先调用它们并拥有 GetFlags 和 House 参数查找。
- 引发位点：`sim/combat/object_health.rs`、`sim/combat/record_kill.rs`、`sim/world/spotlight.rs`、`sim/abduction.rs`、`sim/reverse_engineering.rs`、`sim/superweapon/fire.rs` 和 `sim/superweapon/mod.rs`。
- `sim/house_tracking.rs`（KeepAlive 建筑物）、`sim/power_system.rs`（AuxPower）、`sim/vehicle_theft/driver_kill.rs`（KillDriver）、`sim/world/object_sound.rs`（行动 98）、`audio/vox.rs`（声音）。

## 不包括在内 <a id="not-included"></a>

- 76 从排水管用完或保持运行其触发器，而没有框架的声音边界和覆盖表，这些众议院通行证不会收到。
- PrepareSaveToINI 的参数类型（钩子`0x71F39B`）和操作写入模式（钩子`0x6E3B60`）：VERA 从不写入触发INI。
