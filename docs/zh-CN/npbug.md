---
layout: default
title: "可选的 NPBUG 错误修复扩展"
lang: zh-CN
---

# 可选的 NPBUG 错误修复扩展 <a id="optional-npbug-bug-fix-extension"></a>

[English](../npbug.md) · **简体中文** · [Deutsch](../de/npbug.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


NPBUG 是 VERA20K 自己选择加入的兼容性扩展。它收集从 NPExt（NPatch 扩展）错误修复变更日志中采用的游戏玩法修正：每个链修复了原始游戏所带有的缺陷，因此启用 NPBUG 是故意的、记录在案的与本机行为的偏差，而不是奇偶修复。

该扩展存在是因为报告是兼容性候选者，而不是 VERA 与零售缺陷 - 库存及其策略位于 [#3024](https://github.com/YuriPlanet/vera20k/issues/3024) 中。没有该功能的构建会保留每条本地路径及其固定的金色，每个构建中都有两个故意的例外：在释放单位时捕获的战争工厂仍然会释放它（[#3593](https://github.com/YuriPlanet/vera20k/issues/3593)），以及`Crashable=`运输工具，例如在地面上被摧毁的夜鹰，将其乘客释放出来而不是杀死他们（[#2958](https://github.com/YuriPlanet/vera20k/issues/2958)）。

显式启用它：

```sh
cargo run --release --bin vera20k --features npbug
```

该功能编译为`rules::NPBUG_ENABLED`。使用 NPBUG 记录的保存或网络会话无法在没有它的情况下加载或加入构建，这与其他功能 (`RulesCompatibility`) 相匹配。

## 链条 <a id="chains"></a>

每个实现的修复都会记录它的问题、它采用的 NPExt 变更日志项以及缺陷所在的本机站点（位于更改它的 Rust 旁边）。这些部分遵循 #3024 的行为链。功能支架尚未添加任何行为。

### 规则和重复的 INI 读取 <a id="rules-and-repeated-ini-reads"></a>

### 超级武器和人工智能策略 <a id="superweapon-and-ai-strategy"></a>

### 战斗目标、命令、火灾和伤害资格 <a id="combat-target-order-fire-and-damage-eligibility"></a>

### 武器、波和射弹来源、路径和射程 <a id="weapon-wave-and-projectile-source-path-and-range"></a>

### 建筑布局、构造、经济性和传感器 <a id="building-placement-construction-economy-and-sensors"></a>

### 移动、碰撞、弹射、驻守和生命周期 <a id="movement-crash-ejection-garrison-and-lifecycle"></a>

### 抓捕、精神控制、举升和报复 <a id="capture-mind-control-lift-and-retaliation"></a>

### UI、演示、音频和场景生命周期 <a id="ui-presentation-audio-and-scenario-lifetime"></a>
