---
layout: default
title: "可选的 Phobos 定制辐射类型"
lang: zh-CN
---

# 可选的 Phobos 定制辐射类型 <a id="optional-phobos-custom-radiation-types"></a>

[English](../phobos-custom-radiation.md) · **简体中文** · [Deutsch](../de/phobos-custom-radiation.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建以注册`[RadiationTypes]`，使用`RadType=`绑定物体武器，并读取每种类型的辐射密钥。默认构建保留原始的单个全局 `[Radiation]` 配置。

每个武器的`RadType=` 命名一个`[RadiationTypes]` 条目；不存在、为空或未知的名称会绑定默认的 `Radiation` 条目，该条目读取普通的 `[Radiation]` 部分。每个键都可以为空：省略的键会回退到全局值，因此省略键的后面的规则层会保留较早层的读取。

在`rulesmd.ini`中：

```ini
[RadiationTypes]
0=SOMERADTYPE

[SOMEWEAPON]                       ; WeaponType
RadType=SOMERADTYPE                ; RadType to use instead of default of [Radiation]

[SOMERADTYPE]                      ; RadType
RadDurationMultiple=1              ; integer
RadApplicationDelay=16             ; integer
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadLevelMax=500                    ; integer
RadLevelDelay=90                   ; integer
RadLightDelay=90                   ; integer
RadLevelFactor=0.2                 ; floating point value
RadLightFactor=0.1                 ; floating point value
RadTintFactor=1.0                  ; floating point value
RadColor=0,255,0                   ; integer - Red,Green,Blue
RadSiteWarhead=RadSite             ; WarheadType
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean

[Radiation]
UseGlobalRadApplicationDelay=true  ; boolean
RadApplicationDelay.Building=0     ; integer
RadBuildingDamageMaxCount=-1       ; integer
RadSiteWarhead.Detonate=false      ; boolean
RadSiteWarhead.Detonate.Full=true  ; boolean
RadHasOwner=false                  ; boolean
RadHasInvoker=false                ; boolean
```

绑定类型拥有位点的生命周期 (`RadDurationMultiple`)、衰减节奏 (`RadLevelDelay`)、光 (`RadLightDelay`、`RadLightFactor`、`RadTintFactor`、`RadColor`)、创建时级别钳 (`min(RadLevel, RadLevelMax)`) 以及脚所受到的伤害：每个单元级别按绑定类型分组，每种类型的位点通过类型自己的 `RadSiteWarhead` 应用 `min(level, remaining share of RadLevelMax) x RadLevelFactor`。当`UseGlobalRadApplicationDelay`为假时，每种类型自己的`RadApplicationDelay`控制其站点，而不是共享的全局门。弹头无法解析的类型不会造成任何伤害，就像本地人的弹头缺失跳跃一样。

`RadColor`通过现场的灯光到达现场，剧院在火​​卫一的建设中没有发言权。当`Scenario+1258 == SNOW1` (`RadSite65B5EA..65B684`) 时，零售`RadSiteClass::Activate` 会用符号-128 代替红色和蓝色通道，因此零售区域的颜色来自雪地地图上的剧院。 Phobos 从不运行该代码：它用 `RadSiteExt::CreateLight` 替换整个激活，它仅从绑定类型的 `RadColor` 着色 - 所有三个通道，`min((1000 * channel / 255) * RadTintFactor, 2000)` - 在 `Ext/RadSite` 中的任何地方都没有剧院测试。因此，`RadColor=255,0,255` 类型在每种情况下都是紫色的，包括雪，并且不具备该功能的构建会保留零售替代品。

保留的规则注册表拥有排序的目录；类型的规范名称和绑定的武器 ID 进入模拟配置哈希，并且目录与保留的规则记录跨越保存边界。保存记录了构建能力，并且无法在其他模式下加载。

`RadHasOwner` 和`RadHasInvoker` 归因于站点的损坏。仅当绑定类型需要时，`RadSiteExt::CreateInstance`才会将起爆弹的房屋和发射器复制到站点上，合并保留现有站点的副本，并且每个脚部伤害调用将它们传递给`ReceiveDamage` - 房屋作为其源房屋（本地联盟和信用规则），发射器作为其源对象。没有旗帜的类型则两者都保留，因此它的辐射会中性地照射到每栋房屋。

建筑物通过 `BuildingClass_AI_Radiation @ 0x0043FB23` 接收Phobos构建中的辐射，该分支遵循 `0x0043FB20` 处的操作边缘样本。它为每个活动建筑物运行建筑物地基单元上的每个框架，按绑定类型对每个单元的站点进行分组，将每种类型的总水平固定在其 `RadLevelMax` 处，并通过其自己的弹头将其 `RadLevelFactor` 应用到建筑物。共享门为`RadApplicationDelay.Building`；它的默认`0`意味着“跳过”，因此即使具有该功能，库存规则也会使建筑物免受影响，并且mod会通过设置延迟来选择加入。免疫建筑物、扭曲和时间状态会跳过分支，并且该类型的弹头诗句仍然决定伤害。 Phobos 的钩子测试每个站点的 `RadBuildingDamageMaxCount` 计数器，它永远不会增加，因此该密钥在那里没有可观察到的效果，在这里也没有。

`RadSiteWarhead.Detonate`将站点的足部伤害转化为弹头在目标处爆炸，而不是直接`ReceiveDamage`呼叫，因此弹头自己的`CellSpread`、诗句和效果适用于受害者周围。 `RadSiteWarhead.Detonate.Full`选择`WarheadTypeExt::DetonateAt`形式，然后运行普通的爆炸动画和闪光；如果没有它，站点将进行`DamageAreaWithTarget` 进行的裸露区域调用。弹头无法解析的站点不会造成任何形式的伤害，就像本地人的弹头缺失跳跃一样。

建筑辐射目前采用中性直接接收器。此功能不会加载 Phobos DLL 或建立完整的 mod 兼容性。
