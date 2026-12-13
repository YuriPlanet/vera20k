---
layout: default
title: "可选的 Phobos 遭遇战 AI 去硬编码"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 遭遇战 AI 去硬编码

这些键调整遭遇战电脑阵营硬编码的“最后阶段”行为，以及它在 MCV 部署后的重新集结。它们在每个构建里都生效：规则、模式或地图中出现其中任一个，就会为这局打开 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）；没有打开 Phobos 时，阵营按原版方式清仓、搜猎与集结。

```ini
[General]
AIFireSale=true           ; 布尔值
AIFireSaleDelay=0         ; 整数，帧
AIAllToHunt=true          ; 布尔值
GatherWhenMCVDeploy=true  ; 布尔值
```

没有存活建筑（其类型带 `Factory=`）的电脑阵营会卖掉所有建筑，并派出所有科技对象去搜猎。`AIFireSale` 与 `AIAllToHunt` 分别独立控制这两次调用。`AIFireSaleDelay` 为正时，第一次触发会为各阵营启动一个计时器，出售要等它走完；`All_To_Hunt` 仍然每 tick 发生。紧急状态的第四态与 `Manage_Build_Queue` 自己的搜猎调用不受这两个键控制。

电脑阵营的 MCV 部署成建造场时，`GatherWhenMCVDeploy=no` 会跳过 `HouseClass::MoveGroundForcesToBase`，让起始部队保持原命令。原生代码块只对遭遇战电脑阵营进入：`0x50B730` 对人类或玩家控制的阵营会跳过它。

来源：`src/Ext/House/Hooks.cpp` 在 `0x4FD8F7` 的钩子（`sell all and all in` 块），`src/Ext/House/Body.h` 中的 `AIFireSaleDelayTimer`，以及 `src/Ext/Techno/Hooks.Misc.cpp` 在 `0x739920` 的钩子（`UnitClass::TryToDeploy`，跳过 `0x50C920` 调用）。延迟计时器与 YRpp 的 `TimerStruct<FrameTimer>` 使用相同的当前帧锚点和 `start + delay` 到期方式；它的 `-1` 起始哨兵对应 VERA 的 `None`。

## VERA20K 的归属

- `rules/ruleset.rs` — 四处 `[General]` 读取及其配置哈希。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`），下面每个消费者都先检查它。
- `sim/house_strategy.rs` — 为无工厂块的 `Fire_Sale` 与 `All_To_Hunt` 调用加上门控；计时器与策略状态放在一起。
- `sim/house_state.rs` — 逐阵营持久化的出售延迟计时器。
- `sim/world/world_spawn.rs` — 跳过部署时的地面部队集结调用。

## 适用范围

Ares/Phobos 的键只作用于无工厂块；紧急第四态的出售与 `Manage_Build_Queue` 的搜猎仍无条件执行，与 Phobos 一致。

## 与 Phobos 的差异

某个 Wasm 扩展模块为阵营认领 `Forces` 时，这次集结会被跳过，与该键的取值无关（[认领接管的内容](wasm-modules/status.md)）；Phobos 没有这种认领，没有模块认领时这条路径与它的钩子一致。
