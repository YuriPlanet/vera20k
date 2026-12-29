---
layout: default
title: "Phobos 的停止命令"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 的停止命令

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

[开启 Phobos](phobos.md#the-phobos-switch) 后，停止键按 Phobos 的改写执行。它没有单独的
键；关闭 Phobos 时，停止命令与原版相同。

- **攻击移动。** 停止会结束攻击移动。原版中，交战时被停止的单位之后仍会继续开往攻击移动的
  目的地。
- **区域警戒。** 奉命警戒某区域的单位会放弃原岗位，在停下的地方警戒，不再开回去。
  `DefaultToGuardArea=yes` 的类型（如警犬、狂兽人、恐怖机器人、狂风战车、巨型乌贼）仍警戒区域，
  但以停下的地方为中心。
- **部署武器。** 反复发射部署武器的载具（如部署后的狂风战车）会停止发射并转为警戒。原版只清除
  它的目标，之后它会再次发射。
- **等待进入。** 在建筑外排队等待进入的单位，停止后不再进入。
- **悬崖后的低地。** 单位所在的平地格被画在较高地形后面时，原版会忽略停止命令。现在它会放下
  目标；移动仍会走完。飞在这种地面上空的单位则与别处一样停下。
- **Jumpjet。** 距目的地超过一格时，停在前方的下一格，不再掉头回到脚下那一格。更近的则停在
  目的地。
- **飞机。** 弹药耗尽、正飞回停机位的飞机保留停机位并继续飞。`AirportBound=yes` 且有弹药的飞机放下目标
  后立即返航，不再停在空中等待。其他有弹药的飞机与 Jumpjet 一样，停在前方的下一格。在
  [`ExtendedAircraftMissions=yes`](phobos-extended-aircraft-missions.md) 下警戒某区域的飞机会放弃该区域，
  不再飞回去。

已停在停机位上的飞机，在 [Fix Original Gameplay Bugs](original-bug-fixes.md) 下停止时也保留停机位。

来源（Phobos develop `cd63bf031f`）：`EventClass_RespondToEvent_Stop`，hook `0x4C75DA`，以及从
`0x4C752A` 跳到 `0x4C757D` 的补丁（`src/Misc/Hooks.BugFixes.cpp`），取代原版的
`0x004C75DA..0x004C7629`；`EventClass_Execute_StopCommand`，hook `0x4C7512`
（`src/Ext/Techno/Hooks.Misc.cpp`）。Phobos 0.4.0.2 中，停止命令不清除飞机警戒的地点。

## VERA20K 中的位置

- `rules/ruleset/lookup.rs` — `phobos_stop`。
- `sim/world/world_commands/stop.rs` — 部署武器、目标、岗位和目的地；`world_commands.rs` 保留两者共用的
  部分。
