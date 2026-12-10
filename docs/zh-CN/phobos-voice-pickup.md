---
layout: default
title: "可选的 Phobos 吊运拾起语音"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 吊运拾起语音

`Carryall=yes` 的飞行器收到吊运指令时，原本播放 `VoiceMove=` 的语音。这个键
让吊运有单独的语音：

```ini
[SOMEAIRCRAFT]           ; rulesmd.ini，AircraftType
VoicePickup=             ; Sound entry；默认取 VoiceMove
```

`TechnoClass::ResponseMove @ 0x708FC0` 读取 `VoiceMove=` 列表
（`TechnoType+0x468`，数量 `+0x478`），抽一次 Main 并把其中一条入队。Phobos
钩住同一地址（`src/Ext/Techno/Hooks.cpp`，跳过 `0x709015`）：当飞行器的
`Type->Carryall` 为真、`HasAnyLink()` 成立且 `Destination` 是 `FootClass`
时，改为把 `AircraftTypeExt::VoicePickup` 入队并返回，因此不会抽
VoiceMove 列表。键缺失或声音名无法解析时保留原语音。
QueueVoice 的启用开关与人类玩家门控仍然生效；单条语音不消耗 Main 抽取。

这个键是 `AircraftType` 上的 Phobos 规则读取，因此键本身就会选择 Phobos，
除非 `[General] Phobos=no`、Phobos 设置为 Off，或总开关关闭
（[开关说明](phobos.md#the-phobos-switch)）。

## VERA20K 的实现位置

- `rules/object_type` —— AircraftType 的键探测（使该键能选择 Phobos）与
  解析后的语音（`bind_order_voice_references`）；语音名同时进入套装的
  声音名表。
- `sim/world/selection_voice.rs` —— `VoiceMove` 应答分支，经被接受的
  `carryall_tote_action` 判断。
- `sim/aircraft/carryall.rs` —— 被接受的 Tote 指令：货舱为空、目标为同盟
  Unit 的 `Carryall=`；`What_Action` 与语音共用这组基础条件。

## 残留差异

- 原生钩子判断 `HasAnyLink()` 与 Foot 类型的 `Destination`。VERA 在输入语音
  时没有等价的 link 判断，用被接受的 Tote 动作代替。
- 语音分支复用被接受的 Tote 动作，包含其人类玩家、工厂占位与 Ares
  `CarryallCanLift` 门控。`MoveToObject` 不保留点击选择的是 Tote 还是强制
  移动，因此对也满足 Tote 条件的同盟 Unit 强制移动时，仍可能播放拾起语音。
