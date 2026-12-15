---
layout: default
title: "心控基地车部署与范围圆弧可见性"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 心控基地车部署与范围圆弧可见性

两个独立的 Phobos 全局设置：一个允许被心控的基地车部署，另一个决定哪些所属方能看到建筑的攻击范围圆弧。

## 可部署被心灵控制的基地车

```ini
[General]
AllowDeployControlledMCV=false       ; 布尔值，默认 false
```

设为 `true` 后，被心灵控制的基地车可以部署为建造场，被心控的建造场也可以打包回基地车。转换后的对象会保留控制器、控制器上的捕获节点和捕获光环；对象所属方仍是控制器所属方，解除控制后会回到原所属方。

原版准入点为 `UnitClass::CanDeploySlashUnload @ 0x00700ED0`、`BuildingClass::CanUndeployMCV @ 0x00449C15`、`BuildingClass::IsControllable @ 0x0044F614`、`BuildingClass::CellClickedAction @ 0x00443770` 和 `BuildingClass::SetRallyPoint @ 0x00443AB0`。Phobos 在 `Ext/Unit/Hooks.DeploysInto.cpp:9..16` 挂接 `0x00700ED0`、`0x0044F614`、`0x00443770` 和 `0x00443AB0`；部署事务在 `0x00739956` 和 `0x0044A03C` 处转移控制关系。VERA20K 直接实现准入和转移，不修改原版指令。

控制关系在两个方向都会转移：

- 基地车部署为建造场：新建筑在基地车销毁前接管控制关系。
- 建造场打包为基地车：新载具在建造场销毁前接管控制关系。

被心控的建筑在其他逻辑中仍按被控制处理，只有部署和打包的准入条件发生变化。

> 中立基地车部署为建造场时，仍会进入原版那些假定所属方可正常游戏的归属路径。若要在模组中允许这种部署，请先给电厂、矿场和重工写上中立 `Owner=`；VERA20K 不会为这种原版配置额外增加防崩溃保护。

## 范围圆弧可见性

```ini
[AudioVisual]
RadialIndicatorVisibility=allies     ; owner/self、allies/ally、enemies/enemy、all
```

默认值为 `allies`，控制建筑被选中时、以及放置预览高亮其射程时绘制的武器范围圆弧。

- 当前玩家自己的建筑始终绘制圆弧，不受该值影响。
- 其他所属方的圆弧只有在配置的关系桶包含该所属方时可见：盟友、敌人，或二者都包含（`all`）。
- `owner`/`self` 把圆弧限制为仅所属方可见。Phobos 关闭时，原版 `0x00456776` 调用 `HouseClass::IsHumanPlayer`，因此多人游戏中每个人类所属方仍会看到自己的圆弧。
- 没有当前所属方的观察者会看到全部圆弧，对应 Phobos 的 `IsCurrentPlayerObserver` 分支。

Phobos 的 `BuildingClass_DrawRadialIndicator_Visibility` 钩子位于 `Misc/Hooks.UI.cpp`，地址 `0x00456776`。它保留所属方自己的圆弧，再判断观察者与建筑所属方的关系。VERA20K 在 `app/presentation/radial_indicators.rs` 中实现该查询，规则由 `rules/ruleset/general.rs` 读取。非建筑的 Ares 圆弧仍使用原有的仅所属方可见逻辑，不归本键管理。

共享的 `AffectedHouse` 读取器也接受 `neutral`，但这个钩子只有盟友/敌人两路；中立关系会按 `enemies` 处理，与 Phobos 的二元 `IsAlliedWith` 判断一致。

## 多人游戏

`AllowDeployControlledMCV` 会改变一场对局允许的指令，因此在 Phobos 开启且该键为 `true` 时进入模拟配置摘要。范围圆弧只影响显示，不进入摘要。

## VERA20K 中的归属

- `rules/ruleset/general.rs`：两个字段及 Phobos 读取；默认分别为 `false` 和 `allies`。
- `sim/deploy.rs`：`CanDeploySlashUnload` 准入。
- `sim/world/world_spawn.rs`：建造场打包准入和两个转换路径。
- `sim/capture_manager.rs`：`transfer_mind_control_on_deploy`，重定向控制器节点，并把光环移到替代对象。
- `app/presentation/radial_indicators.rs`：观察者与所属方的关系查询。

## 残余差异

- 捕获光环会跟随替代对象，并切换建筑/单位的 Z 调整。新捕获的对象还会重置攻击连线计时；部署转移保留原节点计时，因为这是一次连续控制，不是重新捕获。
- 中立基地车部署仍如上方所述不安全；这是原版数据配置问题，不是 VERA20K 支持的路径。