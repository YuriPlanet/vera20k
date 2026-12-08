---
layout: default
title: "矿车不被自动攻击"
lang: zh-CN
---

# 矿车不被自动攻击

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

开启“矿车不被自动攻击”后，单位、防御设施、猎杀者和劫车者都不会自行把矿车
选为目标。与矿车停战不同，矿车仍会受到伤害：玩家可以下令攻击矿车，攻击它旁边
的目标时溅射也会伤到它，矿车射击的单位也会像往常一样还击。矿车停战保持原版
玩法，即矿车完全不受爆炸伤害。

该选项默认关闭。在遭遇战界面按 **游戏选项** 并勾选 **矿车不被自动攻击**；
VERA.INI 的 `[Skirmish] NoHarvesterAutoAttack=` 和每个已保存设置都会保留它。
局域网或在线房间采用房主在房间游戏选项第一页上的勾选状态；房间不会保存它。
战役任务和快速匹配不使用它，启动器的网络对战（`tools/spawn`）也没有对应键。
存档和录像保留对局开始时的设置。

该选项保护战争矿车和超时空矿车（`Harvester=yes`）、尤里的奴隶矿车在部署前
（`Enslaves=`）及其奴隶（`Slaved=yes`，无论是否被解放）。这比矿车停战保护得
更多：停战的目标扫描只读取 `[General] HarvesterUnit=` 列表（战争矿车和超时空
矿车），其猎杀者也只检查 `Harvester=yes`。

## 工作原理

VERA 在三个自动选择点检查该选项，并且从不设置场景的停战位（`0x800`）：

- 目标扫描的候选门，位于 `TechnoClass::Evaluate_Candidate`
  `0x006F8009..0x006F8047` 中停战所用的位置（`sim/combat/greatest_threat.rs`），
  单位、建筑或防御设施的每次自动选择都会经过它；
- 猎杀者的选择，在停战的原版门 `0x004CFFB1..0x004CFFD6` 旁边，VERA 将其实现为
  Ares 的 `TechnoExt::AcquireHunterSeekerTarget`（`sim/hunter_seeker.rs`）；
- 劫车者搜索最近的可夺取车辆，即 Ares 的 `TechnoExt::FindHijackTarget`
  `0x10046950`（`sim/vehicle_theft.rs`），由团队脚本启动。玩家自己下令劫持矿车
  仍然会夺取它。

`DamageArea` `0x00489710..0x00489759` 中停战的区域伤害跳过保持关闭，因此溅射会
伤害矿车。还击不需要额外处理：`ShouldRetaliate` `0x007087C0` 没有停战检查，
进行还击的单位会绕过扫描直接设置目标。

`ScenarioSession` 拥有对局实际采用的行为：`no_harvester_auto_attack` 仅在场景
采用房间选项（`RulePolicy::uses_room_options`）时读取
`GameOptions::no_harvester_auto_attack`，而 `no_harvester_auto_attack_spares`
说明三个选择点会放过哪些对象。不同步哈希仅在该选项开启时加入它。

在线时，房主的游戏将其作为 `launch.options.no_harvester_auto_attack` 发送，值为
`true` 或省略（[大厅协议](lobby-protocol.md)），局域网则作为
`body.room.options.no_harvester_auto_attack`。旧版游戏或大厅如何处理它，见
[多人游戏行为和所有权](Networking.md#room-rules)。
