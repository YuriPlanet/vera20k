---
layout: default
title: "泰伯利亚之日的碎片音效"
lang: zh-CN
---

# 泰伯利亚之日的碎片音效

泰伯利亚之日里，弹跳的碎片落地时会发出声响。《尤里的复仇》丢掉了这两个键：`gamemd.exe` 中两个名字都不存在，尽管 `RULESMD.INI` 的 `[VoxelAnims]` 注释里仍写着它们。VERA 按 Firestorm 2.0 的行为读取并播放。没有原版 INI 设置它们，因此原版对局听起来与从前一样。

```ini
; ARTMD.INI：带 Bouncer=yes 的动画
[DBRIS1LG]
BounceSound=SomeSound   ; 默认 none：每次弹跳在碎块处播放
ExpireSound=SomeSound   ; 默认 none：干地上落定时播放

; RULESMD.INI：[VoxelAnims] 类型
[TIRE]
BounceSound=SomeSound
ExpireSound=SomeSound
```

每个值都指向 `SOUNDMD.INI` 的一个 `[SoundList]` 条目。对动画而言，列表中不存在的名字会让该键保持更早的 INI 所设的值，与 `StopSound=` 一样。对 `[VoxelAnims]` 类型则相反：最后设置该键的 INI 获胜（VERA 读取该类型的 `StartSound=` 时也是这个规则），因此地图写了一个缺失的音效，会把规则里指定的音效置为无声；Firestorm 在这种情况下保留规则里的音效。

- **BounceSound=** 在碎块每次弹跳时播放，紧跟其 `BounceAnim=` 之后、弹跳伤害命中目标之前；无论该类型是否指定 `BounceAnim=` 都如此。体素碎块触水即停、不再弹跳，因此不发声。
- **ExpireSound=** 在碎块落到干地或桥面上时播放一次，位于其 `ExpireAnim=` 与随后的伤害之后；无论该类型是否指定 `ExpireAnim=`。落入水中的碎块改为产生尾流与水花，不发声。

只有会弹跳的碎块才会播放这些音效：没有 `Bouncer=yes` 的动画从不读取自己的这两个键。

Firestorm 2.0 证据：`AnimTypeClass::Read_INI` `0x00419181..0x00419216`（AnimType +180/+184）、弹跳步骤 `0x00414CE8..0x00414D0C` 与 `AnimClass::AI` 中的落地 `0x004150D3..0x004150F6`；`VoxelAnimTypeClass::Read_INI` `0x0065F6AA..0x0065F734`（+170/+174）、`VoxelAnimClass::AI` `0x0065EC59..0x0065EC86` 与 `0x0065E482..0x0065E4AF`。代码：`sim::anim_class::bounce` 与 `sim::world::voxel_anim_effects`。

残留：Firestorm 会跳过 `[SoundList]` 索引低字节为 `0xFF` 的音效（索引 255、511、……）：它只把低字节与 -1 比较（`CMP BYTE PTR [..], 0xFF`）。VERA 会播放所有已列出的音效。
