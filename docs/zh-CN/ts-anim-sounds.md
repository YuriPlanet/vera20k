---
layout: default
title: "泰伯利亚之日碎片的声音"
lang: zh-CN
---

# 泰伯利亚之日碎片的声音 <a id="tiberian-sun-debris-sounds"></a>

[English](../ts-anim-sounds.md) · **简体中文** · [Deutsch](../de/ts-anim-sounds.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


泰伯利亚之日让一块弹跳的碎片撞击地面时发出噪音。 《尤里的复仇》丢掉了两个钥匙：`gamemd.exe` 没有保留这两个名字，尽管 `RULESMD.INI` 仍然在其 `[VoxelAnims]` 注释中描述了它们。 VERA 像 Firestorm 2.0 一样读取和播放它们。没有零售 INI 设置它们，因此库存游戏听起来和以前一样。

```ini
; ARTMD.INI: an animation with Bouncer=yes
[DBRIS1LG]
BounceSound=SomeSound   ; default none: plays at the chunk each time it bounces
ExpireSound=SomeSound   ; default none: plays where it comes down on dry ground

; RULESMD.INI: a [VoxelAnims] type
[TIRE]
BounceSound=SomeSound
ExpireSound=SomeSound
```

每个值都命名`SOUNDMD.INI` 的`[SoundList]` 条目。在动画上，列表中不包含的名称会将关键点保留为早期 INI 设置的值，如`StopSound=` 所做的那样。在 `[VoxelAnims]` 类型上，设置键的最后一个 INI 获胜，因为 VERA 读取该类型的 `StartSound=`，因此命名缺失声音的映射会使指定的规则静音；火风暴保持了规则的健全。

- **BounceSound=** 每次弹起时都会播放，就在其 `BounceAnim=` 之后且弹跳损坏其所击中的物体之前，无论该类型是否命名为 `BounceAnim=`。接触水的体素片会停在那里而不会弹跳，因此它不会发出声音。
- **ExpireSound=** 当该作品落在干燥地面上或桥面上时，在其 `ExpireAnim=` 和随后的损坏之后播放一次，无论该类型是否命名为 `ExpireAnim=`。落入水中的棋子会产生尾流和水花，并且不会发出任何声音。

只有弹跳片段才能播放它们：没有 `Bouncer=yes` 的动画永远不会读取自己的动画。

Firestorm 2.0 证据：`AnimTypeClass::Read_INI` `0x00419181..0x00419216` (AnimType +180/+184)、弹跳步 `0x00414CE8..0x00414D0C` 和`AnimClass::AI` `0x004150D3..0x004150F6` 落地； `VoxelAnimTypeClass::Read_INI` `0x0065F6AA..0x0065F734` (+170/+174) 和`VoxelAnimClass::AI` `0x0065EC59..0x0065EC86` 和`0x0065E482..0x0065E4AF`。代码：`sim::anim_class::bounce` 和`sim::world::voxel_anim_effects`。

残差：Firestorm 会跳过 `[SoundList]` 索引以字节 `0xFF`（索引 255、511、...）结尾的声音：它仅将低字节与 -1 (`CMP BYTE PTR [..], 0xFF`) 进行比较。 VERA 播放所有列出的声音。
