---
layout: default
title: "可选的 Phobos 无限遭遇战颜色"
lang: zh-CN
---

# 可选的 Phobos 无限遭遇战颜色

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建，并设置 `[General] SkirmishUnlimitedColors=yes`，就能让开局生成器把任意 `[Colors]` 条目当作玩家颜色。该功能来自 Phobos `Phobos.INI.cpp`，在 `0x0052D21F`（6 字节）处钩住 `InitRules_ThingsThatShouldntBeSerailized`，用 `CCINIClass::ReadBool` 读取该键，然后为进程余下时间修补 `Game_GetLinkedColor`（`0x0069A310`）。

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

补丁自身没有返回，执行会继续进入 `0x0069A317` 处的原生主体。它的 `jne` 总是成立（`2 * index + 1` 是奇数，永不为零），而 `0x0069A328` 的尾部在值小于 9 时仍会读取优先级表。从索引 4 起，函数返回 `2 * index + 1`，`[Colors]` 条目就是生成器发来的索引；在原版 rulesmd.ini 下，索引 6 是第七个条目 `Orange=25,230,255`——正是 Phobos 文档里的例子。索引 0–3 则读取表条目 1、3、5、7（方案 11、29、25、15），解析为 `[Colors]` 条目 5、14、12、7；VERA20K 复现了这两段。该补丁的源码注释是“在此地址禁用 Ares 钩子，好让我们的逻辑运行”：Ares 为它的可定制下拉颜色钩了同样七个字节，这也是 Phobos 把两者列为互斥的原因。VERA20K 没有 Ares 下拉颜色功能，所以这里不需要禁用任何东西。

转换的所有消费方都跟着这个模式走，因为钩子是全局的：开局 `HouseColorMap`、加载画面的参与者行及其地图标记、地图传输文本、触发消息颜色与联机聊天行。因此，不是 `[Colors]` 索引的 YR 大厅优先级在该模式下会显示成另一种颜色——这就是 Phobos 对原版启动器警告的“不良影响”。请通过发送 `[Colors]` 索引的 spawner 客户端启动游戏；正因如此，`phobos` 构建的 spawn.ini 读取器接受整个颜色字节。

## VERA20K 的归属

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
- 原版（非 `phobos`）构建采用 YR 的八个优先级，以及 VERA 从 spawn.ini 读到的额外大厅颜色 9 到 30（[遭遇战颜色](skirmish-colors.md)），并拒绝 8、观战者标记以及 30 之后的任何值。
- VERA 从每个场景的分层规则中读取该键；Phobos 在启动时从 RULESMD.INI 一次性读取（`0x0052D21F`），所以只有在 VERA 中，模式或地图 INI 才能改动它。
