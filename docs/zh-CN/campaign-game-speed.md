---
layout: default
title: "战役游戏速度"
lang: zh-CN
---

# 战役游戏速度

[English](../en/campaign-game-speed.md) | [简体中文](campaign-game-speed.md)

原版游戏中，每个战役任务都以“快”开始；如果游戏不是用 `-SPEEDCONTROL` 启动的，对局内菜单在战役中会隐藏“游戏速度”。即便如此，重新开始和下一关仍会回到“快”。

在 VERA 的战役任务中，按 **Esc** 打开菜单，选择**游戏控制**，就能调整**游戏速度**。和遭遇战一样，离开游戏控制页时，新速度就会生效。

## 作用

- 从“单人游戏”开始的战役以“快”开始，和原版一样。
- 重新开始、任务失败后的重试以及下一关，会保持你当时正在玩的速度。
- 从客户端文件夹的任务列表开始的战役，以你的游戏速度（`[Options] GameSpeed=`）开始；启动器用 `-SPAWN` 文件启动的战役，以启动器给出的速度开始；存档则以保存时的速度开始。之后重新开始和下一关保持你当时正在玩的速度。
- 被击败后，“游戏速度”仍会隐藏，和原版一样。
- `-SPEEDCONTROL` 仍会被接受，但不再改变任何东西。
- 遭遇战、联机游戏和合作战役照旧设置速度。

## 代码

`src/app/match_bootstrap.rs` 中的 `PreparedCampaignStartup::launch_options_at` 会把速度带入重新开始和下一关；`src/app/input/in_game_options.rs` 中的 `input::in_game_options::on_open` 决定“游戏控制”何时显示“游戏速度”。
