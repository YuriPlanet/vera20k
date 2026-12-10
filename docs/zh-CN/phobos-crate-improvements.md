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

所有构建都包含此功能，并通过 Phobos 开关启用。五个键改变箱子的出现位置和 Unit 箱子的产物：箱子可以不出现在水面，载具上限可以配置，无建筑房屋可以被拒绝免费 MCV，抽到的载具也可以重新 roll。

```ini
[CrateRules]                     ; rulesmd.ini
CrateOnlyOnLand=no               ; 布尔值，默认 no
UnitCrateVehicleCap=50           ; 整数，默认 50；负数表示无上限
FreeMCV=no                       ; 原版布尔值；Phobos 下缺省视为 yes
FreeMCV.CreditsThreshold=1500    ; 整数，默认 1500

[UNIT]                           ; 一个 [VehicleTypes] 条目
CrateGoodie.RerollChance=0.0     ; 浮点数，默认 0.0
```

读取 `CrateOnlyOnLand`、`UnitCrateVehicleCap`、`FreeMCV.CreditsThreshold` 或 `CrateGoodie.RerollChance` 中任意一个都算 Phobos 输入，会为该局开启 Phobos。`FreeMCV` 是原版字节，本身不会开启 Phobos。`[General] Phobos=no` 会让这五个键都不生效，启动设置是更外层的答案。存档、回放和联机中的每一方都从规则里拿到相同的解析值。

## `CrateOnlyOnLand`

随机放置器抽到一个格子后，如果该键开启且抽到的是水面格，就在吸附之前直接跳过。它同时作用于开局箱子和拾取后补放的箱子。`no` 保持原版行为：抽到水面就放水面箱子。Phobos 的钩子在 `MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`；VERA 在原版的地图矩形采样器里检查同一个键。

## `UnitCrateVehicleCap`

房屋已跟踪的载具数不超过上限时，Unit 分支才有效（`0x00481C27`）；超过则改为给钱。原版 gamemd 把 50 写死，此键替换该数字。负数表示取消上限，Unit 分支始终有效。计数使用原版比较的载具总数（`HouseClass+0x2E8`），不是按类型分别计数。

## `FreeMCV` 与 `FreeMCV.CreditsThreshold`

在大厅 Bases 选项开启时，没有已跟踪建筑、没有已跟踪的第一个可拥有 `BaseUnit=`、且资金高于下限的房屋会被强制切到 Unit 槽，并得到该基础单位。原版拾取不读 `FreeMCV=`，下限固定为 1500。Phobos 下钩子 `CellClass_GoodieCheck_FreeMCV @ 0x481BB8` 读取该字节，且 Phobos 把构造函数默认值补成 yes（`0x6656B3`），所以缺省键仍会强制 MCV；`FreeMCV=no` 才会关闭。`FreeMCV.CreditsThreshold` 替换 1500，比较是严格的：正好等于阈值不算“资金充足”。

单独写 `FreeMCV` 不会开启 Phobos：没有其他 Phobos 键的游戏仍按原版行为，忽略该字节。

## `CrateGoodie.RerollChance`

随机抽到一个载具类型后，`CrateGoodie=yes` 的候选会以该概率被否决并重新抽取（`CellClass_GoodieCheck_CrateGoodie @ 0x4821BD`）。判定是 `概率 >= Scenario RandomDouble()`，因此每抽到一个 goodie 都会多消耗一个随机数；概率为 0 时不抽，概率为 1.0 时否决所有 goodie。reroll 发生在 BaseUnit 门槛之前，所以即使该次拾取随后会拒绝基础单位，也会先花掉这次抽取。命名的 `UnitCrateType=`、MCV 预占和采矿车捷径不 roll：它们不经过随机循环直接选类型。

当所有 goodie 都被不断否决时 gamemd 会无限重试。VERA 在 1000 次抽取后停止并返回无类型，于是只播放 Unit 槽的动画、不放置载具；因此概率为 1.0 的规则文件不会卡住一帧。

## 残留差异

Phobos 还替换了抽取本身：在本机客户端的 `VisibleRect` 内做菱形采样，并用 `MapClass::NearByLocation` 吸附，使箱子在本地玩家可见范围内更均匀地分布。VERA 的模拟是无头的，没有客户端视图，因此保留原版的地图矩形采样：先在 `MapRect` 上抽 X 再抽 Y，然后用原版的附近可通行格吸附。`CrateOnlyOnLand` 作用于该抽取。开启 Phobos 箱子键时，差异是分布和随机数流；原版玩法不变。
