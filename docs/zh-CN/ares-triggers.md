---
layout: default
title: "Ares 触发事件与动作"
lang: zh-CN
---

# Ares 触发事件与动作

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏按 Ares 运行时，每个构建都会执行这些（[Ares](ares.md)）。其他游戏保留原版触发器主体：0..61 之外的事件类型始终满足，原版的 TechTypeExists/DoesNotExist（60/61）也保持原样。

```ini
[Events]
WARP=1,77,2,3,ChronoSphere   ; 超时空球在路径点 3 的 5 格内开火
LOST=1,85,0,1                ; 该对象被阵营 1 摧毁
FEW=1,82,2,2,HTNK            ; 触发器的阵营至多拥有 2 辆 HTNK
[Actions]
POWER=1,146,11,0,0,0,0,0,200 ; 阵营 0（Value）获得 200 电力（第 8 个记号）
```

这些移植遵循 Rust 旁边引用的已安装 Ares 3.0 实现体：TEventExt 的 HasOccured `0x1004F7A0`（钩子 `0x71E949`）、GetFlags `0x1004F6A0`（钩子 `0x71F683`）、TActionExt 的 Execute `0x100396C0`（钩子 `0x6DD8D7`）与 GetFlags `0x10039930`（钩子 `0x6E3EE0`）。不加载 Ares DLL。

## 事件

Ares 在原版 switch 之前先回答自己的类型。它们都不写持久化标志或锁存：原版 StateA（`0x71F950`）在 59 以上为 false，所以 Ares 的 Persistable 回答（钩子 `0x71F9C0`）永远到不了锁存。

| 类型 | 满足条件 | 抬起者 |
| --- | --- | --- |
| 60, 61 | 指定类型至少存在 Value 个（60）或一个都不存在（61） | 每次逻辑轮询 |
| 62..65 | 对象处于 EMP 之下（62、63）或已不再处于其下（64、65）；63/65 按阵营 Value | EMP 所有者 |
| 66 | 总是 | 聚光灯扫描，在 35 之后 |
| 67..70 | 驾驶员被杀（67、68）或车辆被窃（69、70）；68/70 按阵营 Value | KillDriver、车辆窃取 |
| 71, 72 | 对象被劫持；72 限阵营 Value 的 Techno | 劫持，作用于被劫持者 |
| 73, 74 | 对象劫持了某物；74 限阵营 Value（原所有者） | 劫持，作用于劫持者 |
| 75, 76 | 索引为 Value 的超级武器被激活（75）或停用（76） | 所有者的阵营标签 |
| 77 | 指定超级武器在路径点 Value 的 5 格内开火 | 所有者的阵营标签 |
| 78 | 触发器的阵营逆向工程了指定类型 | 阵营标签轮询 |
| 79, 80 | 某物（79）或指定类型（80）被逆向工程 | 粉碎机，作用于其标签 |
| 81, 82 | 触发器的阵营拥有指定类型至少 Value 个（81）或至多 Value 个（82） | 阵营标签轮询 |
| 83, 84 | 对象被攻击或被摧毁；84 按阵营 Value | 对象迄今存活的每一次伤害 |
| 85 | 对象被阵营 Value 摧毁 | RecordKill |
| 86 | 指定类型至多存在 Value 个 | 每次逻辑轮询 |
| 87, 88 | 阵营 Value 没有 KeepAlive 对象（87）或 KeepAlive 建筑（88） | 阵营标签轮询 |

House Value 是阵营数组下标；87/88 按下文解析。类型名不区分大小写匹配（TechnoTypeClass::Find `0x10007EA0`）；重要类型按各阵营的跟踪计数统计，不重要或不计分的类型按其拥有的对象统计。KeepAlive 建筑是 HouseExt `+0x1C`，由阵营跟踪所有者与 KeepAlive 计数一起保存，并参与哈希。

伤害在没有攻击者时也会抬起 6 与 44，然后在对象存活期间抬起 84 与 83（钩子 `0x5F57B5`）。RecordKill 用摧毁者的阵营抬起 85：单位在 7 之前（钩子 `0x744745`），其他类别在类别测试之后（钩子 `0x702DD6`），而每个类别在 4 之后由来自阵营的击杀抬起（钩子 `0x7032B0`）。新超级武器类型发射时，在通用 Launch 完成后先抬 77 再抬 75（SWTypeExt::Activate `0x10032020`）；Deactivate（`0x100325D0`）在该类型自己的 Deactivate 之后抬 76。

GetFlags 把 62..74、79、80、83、84 定为附着对象事件，75..78、81、82、85、87、88 定为阵营标签事件，86 定为逻辑标签事件。

## 阵营参数

HasOccured 对事件值的查找（钩子 `0x71ED01`、`0x71ED33`、`0x71F06C`、`0x71F1C9`、`0x71F1ED`）把 `<Player @ X>` 选择器当作该起始槽的阵营，把 8997 当作无阵营；其他值仍按国家解析。大多数事件最终走的共享查找，对没有阵营的 Player@X 槽返回 false（原版为 true）。“被阵营攻击”（44）会先把 Player@X 值转成该阵营的下标（钩子 `0x71EE79`）。

## 动作

- 146：House Value 指定的阵营（原版 House 选择器）获得 Value2（第 8 个记号，参数类型 11）的辅助电力。
- 147：每个 Tag 持有此触发器的 Foot——存活、已放置、不在 Limbo、且有 CanKillDriver(1.0) 认可的活驾驶员——其驾驶员被 House Value 指定的阵营夺走，否则归 `Special`；只要有任一 Foot 符合即为真。
- 148：当播报员语音低于语音计数（三个原版标签加 `[EVATypes]`）时，把语音设为 Value（至少 -1）；由客户端应用。
- 149：触发对象在存活期间加入 Value 组。
- 92/93（激活/停用 Firestorm）抬高或降低触发阵营的风暴（[ares-firestorm.md](ares-firestorm.md)）。
- 98（在随机路径点播放声音）在所有已定义路径点中选择，不受 400 上限限制，且没有定义时不抽取任何东西（`0x10039B60`，钩子 `0x6E1780`）。

147 与 149 是附着对象动作。

## VERA20K 中的归属

- `sim/trigger_runtime_ares.rs`：HasOccured、TechTypeExists、Ares 的抬起入口与动作；`sim/trigger_runtime.rs` 先调用它们，并拥有 GetFlags 与阵营参数查找。
- 抬起位置：`sim/combat/receiver_health.rs`、`sim/combat/record_kill.rs`、`sim/world/spotlight.rs`、`sim/abduction.rs`、`sim/reverse_engineering.rs`、`sim/superweapon/fire.rs` 与 `sim/superweapon/mod.rs`。
- `sim/house_tracking.rs`（KeepAlive 建筑）、`sim/power_system.rs`（AuxPower）、`sim/vehicle_theft/driver_kill.rs`（KillDriver）、`sim/world/object_sound.rs`（动作 98）、`audio/vox.rs`（语音）。

## 未包含

- 76：抽取耗尽或保持（hold）在缺少该帧声音边界与覆盖层表的情况下运行其触发器，而那些阵营遍历收不到这两者。
- PrepareSaveToINI 的参数种类（钩子 `0x71F39B`）与动作写入模式（钩子 `0x6E3B60`）：VERA 从不写触发器 INI。
