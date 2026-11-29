---
layout: default
title: "可选Phobos无限冲突颜色"
lang: zh-CN
---

# 可选Phobos无限冲突颜色 <a id="optional-phobos-unlimited-skirmish-colours"></a>

[English](../phobos-skirmish-unlimited-colors.md) · **简体中文** · [Deutsch](../de/phobos-skirmish-unlimited-colors.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建并设置`[General] SkirmishUnlimitedColors=yes`，让生成器将任何`[Colors]`条目作为玩家颜色。该功能是 Phobos `Phobos.INI.cpp`，在 `0x0052D21F`（6 个字节）处挂钩 `InitRules_ThingsThatShouldntBeSerailized`，它使用 `CCINIClass::ReadBool` 读取密钥，然后为剩下的过程修补 `Game_GetLinkedColor` (`0x0069A310`)。

```ini
[General]
SkirmishUnlimitedColors=false  ; source default false
```

## 钩子改变了什么 <a id="what-the-hook-changes"></a>

gamemd 将玩家颜色优先级转换为 `0x0069A310` 处的运行时颜色方案索引。 Vanilla 回答了 `SessionClass` 表 `[3, 11, 21, 29, 13, 25, 17, 15, 5]`，其中涵盖了 YR 的八种多人游戏颜色以及默认颜色。方案列表加倍（每个`[Colors]`条目有两个方案），因此优先级表的奇数索引除以二就是玩家获得的`[Colors]`条目：优先级6选择条目8。

Phobos 在函数条目上写入七个字节：

```text
mov eax, [esp+4]   ; the passed colour index
shl eax, 1
inc eax
```

该补丁没有自己的返回，因此继续执行到 `0x0069A317` 处的本机主体。它的 `jne` 总是被采用（`2 * index + 1` 是奇数，从不为零），`0x0069A328` 的尾部仍然读取优先级表中低于 9 的值。从索引 4 开始，该函数返回 `2 * index + 1` ，`[Colors]` 条目是生成器发送的索引；对于 stock rulesmd.ini，索引 6 是第七个条目，`Orange=25,230,255` — 示例 Phobos 文档。索引 0–3 改为读取表条目 1、3、5 和 7（方案 11、29、25 和 15）并解析为 `[Colors]` 条目 5、14、12 和 7； VERA20K 再现了这两个范围。该补丁的源注释是“在此地址禁用 Ares 挂钩，以便我们的逻辑可以运行”：Ares 为其可定制的下拉颜色挂钩相同的七个字节，这就是 Phobos 将两者列为互斥的原因。 VERA20K 没有 Ares 下拉颜色功能，因此此处没有禁用任何内容。

转换的每个使用者都遵循该模式，因为挂钩是全局的：启动`HouseColorMap`、加载屏幕的参与者行及其地图标记、地图传输文本、触发消息颜色和网络聊天行。因此，不是 `[Colors]` 索引的 YR 大厅优先级在此模式下显示不同的颜色，这是 Phobos 警告股票启动器的“不良影响”。通过发送`[Colors]`索引的spawner客户端启动游戏；因此，`phobos` 版本的 spawn.ini 读取器接受整个颜色字节。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/skirmish_colors.rs` — `SkirmishColorMode`，按键读取及优先级转换；最普通的答案是`rules/color_scheme.rs`。
- `rules/ruleset.rs` — 不可变模式及其配置哈希； `RuleSet::skirmish_colors()` 在没有该功能的构建中永远不会应答此模式，因此调用者不会携带`cfg`。
- `app/frontend/skirmish.rs` — 发射`HouseColorMap`。
- `app/frontend/cncnet_spawn.rs` — spawn.ini 颜色接纳宽度。
- `app/loading/progress_row.rs` / `pump.rs` / `pump/render.rs` — 加载行、其标记图集键和地图传输文本。
- `app/input/messages.rs` — 触发器和网络聊天颜色。

## 残差 <a id="residuals"></a>

- 小冲突外壳在此模式下列出了 YR 的八种下拉颜色；该功能仅更改接收到的索引的解析方式，如 Phobos 文档。 VERA 的 [extra lobby colours](skirmish-colors.md) 不会在键打开的情况下列出，因为钩子为每个索引赋予了自己的含义。
- 保存记录玩家优先级，而不是模式。加载在其他设置下使用该功能进行的保存会重新解析优先级，这与在会话之间编辑密钥的行为相同。
- `-2` 是大厅的随机/观察者标记，而不是条目：挂钩为其返回 `-3`，这不会寻址 `[Colors]` 条目。 VERA 将其固定在条目 0，其中未触及的启动器路径将使观察者采用默认方案。
- 超过 `[Colors]` 末尾的索引会回退到默认方案斜坡，而不是像本机数组那样读取列表。
- 库存（非`phobos`）构建采用YR的八个优先级和VERA的额外大厅颜色从spawn.ini（[skirmish colours](skirmish-colors.md)）9到30，并拒绝8，观察者的以及超过30的任何颜色。
- VERA从每个场景的分层规则中读取密钥； Phobos 在启动时从 RULESMD.INI 中读取一次（`0x0052D21F`），因此只有在 VERA 中模式或映射 INI 才能更改它。
