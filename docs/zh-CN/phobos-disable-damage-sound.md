---
layout: default
title: "关闭建筑受损音效"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 关闭建筑受损音效

Phobos 允许 `BuildingType` 在被击中时不再播放受损音效。建筑的其他音效不受影响，包括 `DieSound`、`VoiceDie`、`CrashingSound` 以及武器命中音效。

```ini
[BuildingType]                  ; rulesmd.ini，或地图的类型数据
DisableDamageSound=yes          ; 布尔值，默认 false
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[BuildingType] DisableDamageSound` | `false` | 跳过建筑自身的 `DamageSound` 和全局受损提示音 |

该键只从 `[BuildingType]` 读取。写在 Infantry、Vehicle 或 Aircraft 类型上的同名键会被忽略，也不会开启 Phobos。键存在时，它像其他 Phobos 键一样为当前场景开启 Phobos；`[General] Phobos=no` 会保留原版音效。

## 跳过哪些请求

`BuildingClass::ReceiveDamage` 在 `0x004426DB` 发起全局 `BuildingDamageSound` 请求。Phobos 的 `BuildingClass_ReceiveDamage_DisableDamageSound` 钩子在这里返回 `0x0044270B`，跳过该请求。`TechnoClass::ReceiveDamage` 的结果 1 分支通常播放两次类型自身的 `DamageSound`，分别位于 `0x0070272E` 和 `0x00702777`；同一钩子分别返回 `0x00702765` 和 `0x007027AE`。三个钩子都会检查 `specific_cast<BuildingClass*>(pThis)` 与 `BuildingTypeExt::Fetch(pBuilding->Type)->DisableDamageSound`（`Ext/BuildingType/Hooks.cpp:389-411`），因此单位即使复用了建筑的音效名也不会被这个键静音。

即使类型同时写了 `DamageSound=`，`DisableDamageSound=yes` 也会屏蔽这两个来源。未设置该键时，`DamageSound` 缺失或无法解析的建筑仍会回退到全局音效，与原版一致。

## VERA20K 的实现位置

- `rules/object_type.rs` 与 `rules/object_type/reader.rs`：仅 BuildingType 的字段，使用 Phobos 的布尔读取器。
- `sim/combat/world_receiver.rs`：结果 1 的类型音效循环，以及全局建筑音效的拦截条件。两处都在发出声音事件前跳过。
- `rules/phobos_switch.rs`：该键在场景中开启 Phobos。

## 残余差异

- 原版的结果表和两个请求点本身没有改动；本功能只拦截它们的音效请求。
- 写了 `DamageSound` 但解析不到声音目录项时，VERA20K 仍按未解析处理；除非设置 `DisableDamageSound`，否则仍走原版全局回退。
