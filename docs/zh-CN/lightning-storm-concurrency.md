---
layout: default
title: "并发闪电风暴"
lang: zh-CN
---

# 并发闪电风暴

*本页由机器翻译；术语、代码与路径保持原样，歧义以英文原文为准。*

原版游戏只保留一组闪电风暴全局变量（`0x00A9FAB4` 及相邻项）：正在肆虐或
倒计时的风暴会拒绝其他任何发射，无论归属
（`LightningStorm::HasDeferment @ 0x0053A0E0`，由 `SuperClass::ClickFire`
检查）。VERA 可通过模组或地图数据提高该上限。原版仍是默认：没有该键时，游戏
按 gamemd 的方式运行。

```ini
; 模组的 RULESMD.INI，或地图
[General]
LightningStormMaxConcurrent=3   ; 1 为原版游戏；夹取到 1..=20
[LightningStormSpecial]         ; 不变：一个超级武器，多次风暴
Type=LightningStorm
```

- 上限统计正在肆虐或倒计时的风暴。风暴的持续时间、开始帧、格子、阵营和云各自
  独立；新风暴会按创建顺序占用第一个空闲实例。光照是共享的：任何正在肆虐的
  风暴都会采用 Ion 光照配置，而第一个带有 Ares `Light.*` 的风暴会应用它。每场
  风暴都会为每个不视为盟友的阵营启动自己的雷达中断。
- 超过上限的发射会像原版一样被拒绝：不消耗充能、不进入冷却，所有者客户端打印
  “风暴已激活”消息。
- 电脑玩家在肆虐数量低于上限时选择目标。倒计时仍占用一个槽位，因此该次发射之后
  仍可能被拒绝。Ares 的 `lightningstorm_inactive` 目标警告只检查有多少风暴正在
  肆虐：它表示达到上限数量的风暴正在肆虐，而不是所有槽位都被占用。
- `Stop`（触发动作 45 和团队脚本）会结束所有正在肆虐的风暴。
- 触发动作 44 和 102 保留原版保护：风暴肆虐时它们不会启动任何东西，倒计时也
  不会允许它们启动。

残留问题：上述触发保护尚未提高到上限；Ares 游戏的触发风暴仍附加到当前 Ares
风暴，而不是预留新实例；存在多个 Ares 风暴时，闪电爆炸读取第一个风暴的
`Lightning.BoltExplosion`；不读取按类型的上限。额外实例是一个存档字段：旧存档
会按它们当时的样子以一个风暴载入（`sim::snapshot::migration`，
[存档兼容性](save-compatibility.md)）。

该键属于规则 INI，因此多人规则摘要已经覆盖它；没有此功能的游戏属于另一个构建，
构建检查会拒绝。

代码：`sim::superweapon::lightning_storm`（`LightningStorm::more`、
`reserve_slot`、`process_one`）以及 `rules::ruleset::general` 中的上限读取
（`LightningStormMaxConcurrent`，默认 1，夹取到 `1..=20`）。
