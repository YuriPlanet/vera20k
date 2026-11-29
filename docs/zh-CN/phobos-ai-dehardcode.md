---
layout: default
title: "可选的Phobos小规模冲突 AI 解硬编码"
lang: zh-CN
---

# 可选的Phobos小规模冲突 AI 解硬编码 <a id="optional-phobos-skirmish-ai-dehardcoding"></a>

[English](../phobos-ai-dehardcode.md) · **简体中文** · [Deutsch](../de/phobos-ai-dehardcode.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


这些键可调整小冲突计算机房的硬编码最后阶段行为及其在 MCV 部署后的重组。它们在每个构建中都起作用：规则、模式或地图中的任何一个都会在游戏中打开Phobos ([the Phobos switch](phobos.md#the-phobos-switch))，如果房子里没有Phobos，就会像原版一样出售、狩猎和重组。

```ini
[General]
AIFireSale=true           ; boolean
AIFireSaleDelay=0         ; integer, frames
AIAllToHunt=true          ; boolean
GatherWhenMCVDeploy=true  ; boolean
```

没有活动建筑且类型为 `Factory=` 的计算机房会出售所有建筑并发送所有技术进行狩猎。 `AIFireSale` 和`AIAllToHunt` 独立地对这两个调用进行门控。如果 `AIFireSaleDelay` 为正值，第一个触发器会启动每个房屋的计时器，并等待销售完成； `All_To_Hunt` 仍然会在每个刻度线发生。状态四的紧急封锁和`Manage_Build_Queue`自己的寻线呼叫没有被门控。

当计算机公司的 MCV 部署到其建造场时，`GatherWhenMCVDeploy=no` 会跳过 `HouseClass::MoveGroundForcesToBase`，将首发力量留在其现有命令上。仅在小规模冲突计算机房屋中输入本地块：`0x50B730` 会在人类或玩家控制的房屋中跳过它。

来源： `0x4FD8F7` 处的 `src/Ext/House/Hooks.cpp` 挂钩（`sell all and all in` 块）、`src/Ext/House/Body.h` 中的 `AIFireSaleDelayTimer` 以及 `0x739920` 处的 `src/Ext/Techno/Hooks.Misc.cpp` 挂钩（`UnitClass::TryToDeploy`，跳过 `0x50C920` 调用）。延迟计时器使用与 YRpp 的 `TimerStruct<FrameTimer>` 相同的当前帧锚点和 `start + delay` 到期时间；它的`-1` 起始哨兵是VERA 的`None`。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — 四个 `[General]` 读取及其配置哈希。
- `rules/phobos_switch.rs` — Phobos 是否播放 (`RuleSet::phobos`)，下面的每个消费者都会首先检查。
- `sim/house_strategy.rs` — 控制无工厂块的 Fire_Sale 和 All_To_Hunt 调用；计时器与策略状态一起存在。
- `sim/house_state.rs` — 每个房屋的持续销售延迟计时器。
- `sim/world/world_spawn.rs` — 跳过部署的地面部队重组呼叫。

## 残差 <a id="residuals"></a>

- Ares/Phobos 钥匙仅适用于无工厂区块；紧急四级出售和 `Manage_Build_Queue` 的狩猎仍然是无条件的，就像在Phobos上一样。
