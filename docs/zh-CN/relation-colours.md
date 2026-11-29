---
layout: default
title: "关系颜色"
lang: zh-CN
---

# 关系颜色 <a id="relation-colours"></a>

[English](../relation-colours.md) · **简体中文** · [Deutsch](../de/relation-colours.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA 功能；原版游戏没有这样的观点。

地图上有很多玩家，他们的颜色很难区分。按 **关系颜色** 键（默认情况下为 Alt+A），游戏会根据每个人与你的立场来吸引他们：你自己的一方为蓝色，你的盟友为绿色，你的敌人为红色。再次按下即可查看真实的播放器颜色。

- **改变颜色的因素：**单位和建筑物、您正在放置的建筑物的轮廓、以其发射器颜色绘制的子弹、雷达上的点和超级武器计时器。
- **保持真实颜色的因素：**侧边栏、分数屏幕、消息列表、目标和规划线、距离环、激光和信标。
- **民用和其他被动式房屋**保持自己的颜色。
- **联盟。** 比赛期间与您结盟的家族会变成绿色，而联盟结束的家族会变成红色。
- **观察者**没有自己的一面，因此钥匙对他们来说没有任何改变。

## 它是什么和不是什么 <a id="what-it-is-and-is-not"></a>

- 只有您自己的屏幕发生变化。网络上没有任何内容，其他玩家可以看到自己的颜色，并且回放和保存不受影响。
- 每场比赛都以真实球员的颜色开始。

## 按键 <a id="keys"></a>

关键是“键盘选项”VERA 类别中的“关系颜色”，可以在那里更改或删除。在键盘文件中，它是`[Hotkey] RelationColors=`，`RelationColors=0` 将其删除。

## 代码 <a id="code"></a>

`src/app/presentation/state.rs`中的`MatchPresentationState::rebuild_relation_color_map`和`relation_house_colors`；三种颜色是`src/rules/house_colors.rs` 中的`RELATION_*` 条目。
