---
layout: default
title: "自定义出售建造动画长度"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义出售建造动画长度

带有 `UndeploysInto=` 的建筑被出售（而不是收起重新部署）时，原版只会逆向播放
建造动画序列的最后 23 帧。`SellBuildupLength` 可以改变出售进入就绪状态的
建造动画阶段。

```ini
[SOMEBUILDING]                 ; BuildingType，rulesmd.ini
SellBuildupLength=23           ; 整数，默认 23
```

该键只作用于普通出售：建筑处于 Selling 任务、类型带有 `UndeploysInto=`，且没有
ArchiveTarget。通过反部署/重新部署路径收起，或带有 ArchiveTarget 的出售，仍使用
正常的打包序列，不读取该键。数值是出售进入就绪状态的精确动画帧，不是下限。
原版值为 23；缺失、无效或 Phobos 关闭时都保持 23。

`SellBuildupLength` 是规则键，不是 ART 键。游戏把 Phobos 开关留在 Auto 时，这个
键本身会选中 Phobos；`[General] Phobos=no` 则关闭它并播放原版 23 帧。该键改变的是
打包动画何时就绪，不改变建造控制的起始帧、帧数或速率。

## 原生位置

- `BuildingClass::UpdateAnimation @ 0x004509D0` 的无 ArchiveTarget 出售分支
  `0x00451186..0x004511DF` 在 `0x004511D6` 读取动画值：
  `cmp dword ptr [esi+0xF8], 0x17`。`0x004511DD` 在值不等于 23 时跳到 Skip
  `0x004511E6`；Continue `0x004511DF` 写入 `+0x6DD` 的就绪字节，随后完成该阶段。
- Phobos 的 `BuildingClass_AnimationAI_SellBuildup` 位于 `0x4511D6`
  （`src/Ext/Building/Hooks.cpp:381-388`），替换这七字节的比较和跳转。当
  `BuildingTypeExt::SellBuildupLength == Animation.Value` 时返回 Continue
  `0x4511DF`，否则返回 Skip `0x4511E6`。
- `BuildingTypeExt::SellBuildupLength` 是 `Valueable<int>`，构造默认 23
  （`src/Ext/BuildingType/Body.h:65,197`），在 `Body.cpp:220` 通过 `exINI`
  （规则段）读取，因此键位于 `rulesmd.ini`。
- VERA 通过 `rules/object_type/reader.rs` 把它读入
  `ObjectType::phobos_sell_buildup_length`（`src/rules/object_type.rs`）；
  `ObjectType::sell_buildup_length` 在 Phobos 关闭时返回 23。
  `archive_less_sale_length`（`src/sim/production/production_sell.rs`）只对
  无 ArchiveTarget 的 Selling 路径应用该键，`BuildingBody::update`
  （`src/sim/building_construction.rs`）按精确相等比较阶段值。
- `rules/ruleset/config_hash.rs` 在 Phobos 生效且长度偏离默认值时把它计入多人
  规则摘要；显式写 23 不改变旧摘要。

## 残留差异

- 只改变无 ArchiveTarget 的普通出售。带 ArchiveTarget 或明确反部署命令的出售
  仍按序列末尾进入就绪。
- 与原版钩子一样按精确相等比较。建造序列永远到不了的数值不会让出售提前完成。
- 该键不改变建造 SHP 的帧映射、速率或逆向播放方式，只移动出售进入下一阶段的那一帧。
