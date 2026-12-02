---
layout: default
title: "可选的 NPBUG 缺陷修复扩展"
lang: zh-CN
---

# 可选的 NPBUG 缺陷修复扩展

NPBUG 是 VERA20K 自己选择加入的兼容性扩展。它汇集了从 NPExt（NPatch 扩展）的缺陷修复变更日志中采纳的玩法修正：每条行为链修的都是原版游戏自带的缺陷，因此启用 NPBUG 是与原生行为之间有意为之、有案可查的偏离，而不是一致性修复。

之所以单列这个扩展，是因为这些报告属于兼容性候选，而非 VERA 对齐原版的缺陷——清单与处置策略见 [#3024](https://github.com/YuriPlanet/vera20k/issues/3024)。不含该功能的构建保留每条原生路径及其固定的基准，只有两个例外在每个构建里都生效：出厂途中被占领的战争工厂仍会让该单位出厂（[#3593](https://github.com/YuriPlanet/vera20k/issues/3593)）；`Crashable=` 运输载具（如在地面上被摧毁的夜鹰）会让乘客下机，而不是把他们杀死（[#2958](https://github.com/YuriPlanet/vera20k/issues/2958)）。

显式启用：

```sh
cargo run --release --bin vera20k --features npbug
```

该功能编译为 `rules::NPBUG_ENABLED`。用 NPBUG 记录的存档或联机会话，无法在没有该功能的构建中加载或加入，与其他能力（`RulesCompatibility`）一致。

## 行为链

每条已实现的修复都在改动它的 Rust 代码旁边，记录对应的问题、采纳的 NPExt 变更日志条目，以及缺陷所在的原生位置。各节按 #3024 的行为链划分。能力脚手架目前尚未加入任何行为。

### 规则与重复的 INI 读取

### 超级武器与 AI 策略

### 战斗目标、命令、开火与伤害资格

### 武器、波次与弹丸的来源、路径和射程

### 建造放置、建造、经济与传感器

### 移动、坠毁、弹出、驻军与生命周期

### 占领、精神控制、抬升与报复

### UI、表现层、音频与场景生命周期
