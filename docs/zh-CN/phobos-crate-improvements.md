---
layout: default
title: "Phobos 箱子改进"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 箱子改进

所有构建都包含此功能，并通过 Phobos 开关启用。六个键改变箱子的出现位置和 Unit 箱子的产物：箱子可以不出现在水面，载具上限可以配置，无建筑房屋可以被拒绝免费 MCV，满血的 HealBase 接收者不再散射，抽到的载具也可以重新 roll。Phobos 生效时，随机放置器还会在场景的可玩格内均匀抽取，而不是原版的 `MapRect` 方形。

```ini
[CrateRules]                     ; rulesmd.ini
CrateOnlyOnLand=no               ; 布尔值，默认 no
UnitCrateVehicleCap=50           ; 整数，默认 50；负数表示无上限
FreeMCV=no                       ; 原版布尔值；Phobos 下缺省视为 yes
FreeMCV.CreditsThreshold=1500    ; 整数，默认 1500
HealBaseNoScatter=yes            ; 布尔值，默认 yes

[UNIT]                           ; 一个 [VehicleTypes] 条目
CrateGoodie.RerollChance=0.0     ; 浮点数，默认 0.0
```

读取 `CrateOnlyOnLand`、`UnitCrateVehicleCap`、`FreeMCV.CreditsThreshold`、`HealBaseNoScatter` 或 `CrateGoodie.RerollChance` 中任意一个都算 Phobos 输入，会为该局开启 Phobos。`FreeMCV` 是原版字节，本身不会开启 Phobos。`[General] Phobos=no` 会让这六个键都不生效，启动设置是更外层的答案。存档、回放和联机中的每一方都从规则里拿到相同的解析值。

## `CrateOnlyOnLand`

随机放置器抽到一个格子后，如果该键开启且抽到的是水面格，就在吸附之前直接跳过。它同时作用于开局箱子和拾取后补放的箱子。`no` 保持原版行为：抽到水面就放水面箱子。Phobos 的钩子在 `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`；VERA 在原版的地图矩形采样器里检查同一个键。

## `UnitCrateVehicleCap`

房屋已跟踪的载具数不超过上限时，Unit 分支才有效（`0x00481C27`）；超过则改为给钱。原版 gamemd 把 50 写死，此键替换该数字。负数表示取消上限，Unit 分支始终有效。计数使用原版比较的载具总数（`HouseClass+0x2E8`），不是按类型分别计数。

## `FreeMCV` 与 `FreeMCV.CreditsThreshold`

在大厅 Bases 选项开启时，没有已跟踪建筑、没有已跟踪的第一个可拥有 `BaseUnit=`、且资金高于下限的房屋会被强制切到 Unit 槽，并得到该基础单位。原版拾取不读 `FreeMCV=`，下限固定为 1500。Phobos 下钩子 `CellClass_GoodieCheck_FreeMCV @ 0x481BB8` 读取该字节，且 Phobos 把构造函数默认值补成 yes（`0x6656B3`），所以缺省键仍会强制 MCV；`FreeMCV=no` 才会关闭。`FreeMCV.CreditsThreshold` 替换 1500，比较是严格的：正好等于阈值不算“资金充足”。

单独写 `FreeMCV` 不会开启 Phobos：没有其他 Phobos 键的游戏仍按原版行为，忽略该字节。

## `HealBaseNoScatter`

HealBase 分支对同房屋的每个接收者发送 `Health - Type.Strength`，走 `ReceiveDamage(.., C4Warhead=, ..)`（`0x00482C61`）。原版对满血接收者发送 0，随后伤害尾部的散射检查会执行。该键开启时，Phobos 改发 `-1`，因此满血或超血的接收者会记为受击并留在原地。默认是 yes；`no` 恢复原版的 0 伤害包。散射本身是原版行为：0 伤害的 Unit 会走 `TechnoClass::ReceiveDamage` 的 SCATTER 尾部（`0x00702B47..0x00702D0B`）；当该尾部的门槛放行时（电脑所属、`[CombatDamage] PlayerScatter=yes` 或军衔的 Scatter 能力），它会移动到附近的可通行格。建筑没有 locomotor，两种设置下都不会散射。

VERA 的原版伤害包在 0 伤害时返回 `Unaffected`，从未到达散射尾部。现在 HealBase 拾取在伤害包为 0 时会显式执行该尾部（该键关闭或 Phobos 关闭）；键开启时负数伤害包走普通伤害路径。

## `CrateGoodie.RerollChance`

随机抽到一个载具类型后，`CrateGoodie=yes` 的候选会以该概率被否决并重新抽取（`CellClass_GoodieCheck_CrateGoodie @ 0x4821BD`）。判定是 `概率 >= Scenario RandomDouble()`，因此每抽到一个 goodie 都会多消耗一个随机数；概率为 0 时不抽，概率为 1.0 时否决所有 goodie。reroll 发生在 BaseUnit 门槛之前，所以即使该次拾取随后会拒绝基础单位，也会先花掉这次抽取。命名的 `UnitCrateType=`、MCV 预占和采矿车捷径不 roll：它们不经过随机循环直接选类型。

当所有 goodie 都被不断否决时 gamemd 会无限重试。VERA 在 100,000 次抽取后停止并返回无类型，于是只播放 Unit 槽的动画、不放置载具；因此概率为 1.0 的规则文件不会卡住一帧。略低于 1.0 的有效概率仍能成功：0.9999 平均约需 10,000 次。

## 分布

Phobos 还替换了抽取本身：在 `MapClass::VisibleRect`（`MapClass+0xFC`，即地图的 `[Map] LocalSize=` 可玩区域矩形）内做菱形采样，并用 `MapClass::NearByLocation` 吸附，使箱子均匀分布在可玩区域内，而不是堆积在边缘。Phobos 生效时，VERA 同样在可玩格内均匀抽取：在 Scenario 随机数流上对原版 `MapRect` 方形抽签，并丢弃落在 `IsCellInPlayfield` 之外或没有 `CellClass` 的抽签，使每个可玩格概率相同。原版采样器会保留这些抽签，再让附近可通行格吸附把它们拉回地图内，从而使边缘格获得额外权重。原版玩法保留原版抽取和随机数流；Phobos 局的随机数流与原版和 Phobos 本身都不同。

## 残留差异

VERA 通过对 `MapRect` 做拒绝采样来实现可玩格均匀分布，而不是直接使用 Phobos 的 `VisibleRect` 菱形公式（`(XP + YP) / 2`、`(YP - XP) / 2`）与 `MapClass::NearByLocation` 吸附。可玩区域上的空间分布同样均匀，但具体的随机数流和吸附位置与 Phobos 钩子不同。
