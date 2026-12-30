---
layout: default
title: "Phobos：被心控单位的命令"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos：被心控单位的命令

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

[开启 Phobos](phobos.md#the-phobos-switch) 后，被心控的单位会立刻为新主人继续原来的攻击移动。
目的地是原主人选的位置，因此它可能离开控制它的单位；重新下令即可改变。此行为没有对应的键。

原版以及关闭 Phobos 时，被控单位会先停下。交战时被控的单位仍记得这次攻击移动：再打完一个目标
（常常是原来的友军）后才继续前进；没有这样的目标，就停在被控制的地方。

两者更换所属方的方式相同：移动、攻击和区域警戒会结束，攻击移动则可能继续。原版的
`CaptureUnit`（`0x00471D40`）随后把该单位的命令重置为 Guard（`0x00471EA5`）。Phobos 替换了
这个函数（hook `0x471D40`，`src/Ext/CaptureManager/Body.cpp`，Phobos 0.4.0.2），没有这次重置。

电脑玩家之后仍会自行决定如何使用被控单位。[RA2 模式](ra2-mode.md)的心控流程有自己的 Guard
命令，保持不变。

## VERA20K 中的位置

- `rules/ruleset/lookup.rs` — `captive_keeps_orders`。
- `sim/capture_manager.rs` — `capture_unit_with_ring`。
