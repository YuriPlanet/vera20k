---
layout: default
title: "可选的 Phobos 无限遭遇战颜色"
lang: zh-CN
---

# 可选的 Phobos 无限遭遇战颜色

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

在 Phobos 中，设置 `[General] SkirmishUnlimitedColors=yes` 后，开局生成器可以使用 `[Colors]` 中的更多条目作为玩家颜色。VERA20K 暂未支持此设置。

```ini
[General]
SkirmishUnlimitedColors=false  ; 源码默认 false
```

## 钩子改了什么

gamemd 在 `0x0069A310` 把玩家颜色优先级转换成运行时颜色方案索引。原版返回 `SessionClass` 表 `[3, 11, 21, 29, 13, 25, 17, 15, 5]`，覆盖 YR 的八种多人颜色再加默认色。方案表是翻倍的（每个 `[Colors]` 条目对应两个方案），所以优先级表中的奇数索引除以二，就是玩家拿到的 `[Colors]` 条目：优先级 6 选中条目 8。

Phobos 在函数入口覆写七个字节：

```text
mov eax, [esp+4]   ; 传入的颜色索引
shl eax, 1
inc eax
```

在 Phobos 中，优先级 0–3 对应表项 1、3、5、7，使用配色方案 11、29、25、15，分别指向 `[Colors]` 中的第 5、14、12、7 号条目。从索引 4 开始，配色方案编号为 `2 * 索引 + 1`。例如，使用原版规则时，索引 6 会选中第七种颜色 `Orange=25,230,255`。

Phobos 将这一映射用于玩家颜色、加载界面、地图标记、地图传输文字、触发消息和聊天。Phobos 要求开局生成器传入颜色索引，使用大厅优先级时颜色可能不同。这一选项与 Ares 的下拉列表颜色功能互斥。

VERA20K 提供了额外的[遭遇战颜色](skirmish-colors.md)。在规则或地图中设置 `SkirmishUnlimitedColors` 不会生效。

## 尚未启用的实现

以下代码在当前版本中尚未启用，启动选项和地图设置都无法开启这些功能。

- `rules/skirmish_colors.rs` —— `SkirmishColorMode`、键读取与优先级转换；原版答案仍在 `rules/color_scheme.rs`。
- `rules/ruleset.rs` —— 不可变模式及其配置哈希；没有该特性的构建中，`RuleSet::skirmish_colors()` 永不返回此模式，因此调用方不必带 `cfg`。
- `app/frontend/skirmish.rs` —— 开局 `HouseColorMap`。
- `app/frontend/cncnet_spawn.rs` —— spawn.ini 颜色准入宽度。
- `app/loading/progress_row.rs` / `pump.rs` / `pump/render.rs` —— 加载行、其标记图集键与地图传输文本。
- `app/input/messages.rs` —— 触发与联机聊天颜色。

## 残留

- 该模式下遭遇战界面仍列出 YR 的八种下拉颜色；该功能只改变收到的索引如何解析，与 Phobos 文档一致。打开该键时不会列出 VERA 的[额外大厅颜色](skirmish-colors.md)，因为钩子让每个索引都有了各自含义。
- 存档记录的是玩家优先级，不是模式。用另一设置加载启用该功能时做的存档，会重新解析这些优先级——与两次会话之间改键的行为相同。
- `-2` 是大厅的随机/观战者标记，不是条目：钩子对它返回 `-3`，不指向任何 `[Colors]` 条目。VERA 把它钳制到条目 0，而未改动的启动器路径会让观战者停在默认方案。
- 超出 `[Colors]` 末尾的索引会回退到默认方案渐变，而不是像原生数组那样读过列表末尾。
