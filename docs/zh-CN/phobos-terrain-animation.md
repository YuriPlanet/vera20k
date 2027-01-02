---
layout: default
title: "地形动画扩展与地形摧毁特效"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 地形动画扩展与地形摧毁特效

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本功能已在所有构建中可用。可用于 `TerrainTypes` 的 `AnimationLength=`、`DestroyAnim=`、`DestroySound=` 或任意其他 Phobos 键都会打开本局的 Phobos 开关。开关关闭时，只有 `SpawnsTiberium=yes` 的地形运行原版动画，其他动画类型停在第一帧。

开关打开后，所有 `IsAnimated=yes` 的地形都会播放动画。非生成器只循环自己的帧，不执行矿石扩散。在 `rulesmd.ini` 中：

```ini
[TREE_ANIM]                        ; TerrainType
IsAnimated=yes                     ; 原版动画开关
AnimationLength=17                 ; 整数，帧数；省略时 = 图像总帧数 / 2
HasDamagedFrames=no                ; 布尔值；为 yes 时省略默认值为总帧数 / 4
DestroyAnim=DUST,EXPLOSION         ; AnimType 列表；摧毁时随机播放一项
DestroySound=TERRDIE               ; 摧毁时播放的 VocClass 条目
```

`AnimationLength=` 覆盖循环长度。未设置时，长度为图像总帧数的一半；`HasDamagedFrames=yes` 时为四分之一。读取器通过 `0x0071E0A6` 处的钩子，在每一趟 `TerrainTypeClass::ReadINI @ 0x0071DEA0` 中保留各字段，因此后续规则层、模式层或地图层只会覆盖它点名的键。`DestroyAnim=` 是列表：每一趟都会用已注册的 AnimType 替换它，未知名称会被跳过。`DestroySound=` 使用当前 Voc 注册表；`none` / `<none>` 会清除它，未知的非空名称保留原值。

`TerrainClass_AI_Animated @ 0x0071C84D` 替换了到 `0x0071C8D5` 为止的原版代码。原版只有矿石生成器会进入动画；Phobos 对所有 `IsAnimated` 类型都进入，在 `AnimationLength` 处重置阶段，然后仅在 `SpawnsTiberium=yes` 时扩散矿石。VERA 在开关关闭时保留原版重置，在开启时使用 Phobos 循环。矿石生成器仍使用 `SpawnsTiberium.*` 字段；普通树木只更换帧。

摧毁时，标准 `TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C` 路径调用 `PlayDestroyEffects`：先播放 `DestroySound=`，再由 `ScenarioClass::Random.RandomRanged(0, size - 1)` 选择列表中的一项，因此抽取属于场景的确定性 RNG 流。空列表不播放动画。

## 兼容说明

- `HasDamagedFrames=yes` 在本页只影响默认循环长度；受损帧偏移、崩解帧分支（`TerrainClass_Draw_PickFrame @ 0x0071C1FE` 与 `TerrainClass_AI_Crumbling @ 0x0071C812`）以及 `HasCrumblingFrames=`/`CrumblingSound=` 属于[地形对象的损伤帧、倒塌动画与可通行/可建造](phobos-terrain-objects.md)。
- `AnimationLength=0` 是允许读入的整数，但无法构成可用循环；请视为不支持的自定义数据。

这些字段按类型保留在规则流程的所有者中；只有 Phobos 开关打开时才进入模拟配置哈希，并随保留的规则记录跨越存档边界。开关关闭的存档精确重放原版动画；开启的存档保留自定义循环与摧毁特效。

本功能不加载 Phobos DLL，也不建立完整的 mod 兼容性。
