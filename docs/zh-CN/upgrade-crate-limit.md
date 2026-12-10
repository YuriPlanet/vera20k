---
layout: default
title: "升级宝箱上限"
lang: zh-CN
---

# 升级宝箱上限

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

原版给每个单位各一次 Armor、Firepower、Speed 宝箱。设置升级宝箱上限后，同一
单位可以重复拿同一种宝箱，最多到上限（滑条档位为 2、4、8……1024 次）。每箱都
叠加第一箱的加成：原版规则下，第二个 Armor 宝箱让单位坦度变为 2 倍而非 1.5
倍，第二个 Firepower 宝箱让火力变为 3 倍而非 2 倍，第二个 Speed 宝箱让速度变为
1.4 倍。速度上限为原速度的 3 倍：已经达到该速度的单位不会再拿 Speed 宝箱，
此时宝箱改为给钱，和原版中已拿过唯一一个 Speed 宝箱的单位一样。

默认关闭，即按原版规则。在遭遇战界面按 **Game Options**，拖动 **Upgrade Crate
Limit** 滑条；`VERA.INI` 的 `[Skirmish] UpgradeCrateLimit=` 和每份已保存设置都会
保留它。启动器的网络对局（`tools/spawn`）可以在 spawn 文件里设
`[Settings] UpgradeCrateLimit=`。LAN 与在线房间的 Game Options 框还不提供这个
滑条；LAN 房间的选项仍会携带该值。战役任务不启用它。存档保留对局开始时的设置。

## 工作原理

gamemd 在挑选宝箱种类时（`0x00481C69`、`0x00481CDE`、`0x00481D0B`）以及每种
宝箱的处理分支里，都会跳过倍率不再为 1.0 的单位。开启该选项后，VERA 记录单位
每种宝箱拿了多少次（`CrateMultipliers::levels`），并允许它在上限以内再拿一次。
单位拿了 `n` 个倍率为 `m` 的宝箱后为 `1 + n * (m - 1)`；倍率小于 1 时改为连乘
`n` 次。

`ScenarioSession::upgrade_crate_limit` 只在场景使用房间选项的地方读取
`GameOptions::upgrade_crate_limit`，并夹到 2–1024；0 或 1 按原版分支处理。失同步
哈希只在设置后才加入该选项与单位的计数。
