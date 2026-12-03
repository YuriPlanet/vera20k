---
layout: default
title: "可选的 Phobos 自定义辐射类型"
lang: zh-CN
---

# 可选的 Phobos 自定义辐射类型

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，会注册 `[RadiationTypes]`，允许物体武器用 `RadType=` 绑定，并读取各类型的辐射键。默认构建保留原有的单一全局 `[Radiation]` 配置。

每个武器的 `RadType=` 指定一个 `[RadiationTypes]` 条目；名称缺失、为空或未知时绑定默认的 `Radiation` 条目，后者读取原版 `[Radiation]` 节。每个键都可留空：省略的键回退到全局值，因此后续规则层省略某键时会保留更早层的读取结果。

`rulesmd.ini` 中：

```ini
[RadiationTypes]
0=SOMERADTYPE

[SOMEWEAPON]                       ; WeaponType
RadType=SOMERADTYPE                ; 用它替代默认的 [Radiation]

[SOMERADTYPE]                      ; RadType
RadDurationMultiple=1              ; 整数
RadApplicationDelay=16             ; 整数
RadApplicationDelay.Building=0     ; 整数
RadBuildingDamageMaxCount=-1       ; 整数
RadLevelMax=500                    ; 整数
RadLevelDelay=90                   ; 整数
RadLightDelay=90                   ; 整数
RadLevelFactor=0.2                 ; 浮点数
RadLightFactor=0.1                 ; 浮点数
RadTintFactor=1.0                  ; 浮点数
RadColor=0,255,0                   ; 整数——红、绿、蓝
RadSiteWarhead=RadSite             ; WarheadType
RadSiteWarhead.Detonate=false      ; 布尔
RadSiteWarhead.Detonate.Full=true  ; 布尔
RadHasOwner=false                  ; 布尔
RadHasInvoker=false                ; 布尔

[Radiation]
UseGlobalRadApplicationDelay=true  ; 布尔
RadApplicationDelay.Building=0     ; 整数
RadBuildingDamageMaxCount=-1       ; 整数
RadSiteWarhead.Detonate=false      ; 布尔
RadSiteWarhead.Detonate.Full=true  ; 布尔
RadHasOwner=false                  ; 布尔
RadHasInvoker=false                ; 布尔
```

绑定类型掌管辐射区的生命周期（`RadDurationMultiple`）、衰减节奏（`RadLevelDelay`）、光照（`RadLightDelay`、`RadLightFactor`、`RadTintFactor`、`RadColor`）、创建时的等级钳制（`min(RadLevel, RadLevelMax)`），以及 Foot 承受的伤害：各单元格的等级按绑定类型分组，每种类型的辐射区通过该类型自己的 `RadSiteWarhead`，施加 `min(level, RadLevelMax 的剩余份额) × RadLevelFactor`。`UseGlobalRadApplicationDelay` 为 false 时，各类型用自己的 `RadApplicationDelay` 为其辐射区把关，而不是共享的全局门槛。弹头无法解析的类型不造成伤害，与原生在弹头缺失时跳过一致。

`RadColor` 经辐射区的光照进入战场，而在 Phobos 构建中地形不再参与。原版 `RadSiteClass::Activate` 在 `Scenario+1258 == SNOW1`（`RadSite65B5EA..65B684`）时把红、蓝通道替换为有符号 -128，因此原版辐射区在雪地地图上颜色取自地形。Phobos 从不运行那段代码：它用 `RadSiteExt::CreateLight` 替换整个激活过程，只按绑定类型的 `RadColor` 着色——三个通道都算，`min((1000 * channel / 255) * RadTintFactor, 2000)`——`Ext/RadSite` 里没有任何地形判断。因此 `RadColor=255,0,255` 的类型在任何场景（包括雪地）都是紫色；未启用该能力的构建保留原版替换。

保留的规则注册表持有有序目录；类型的规范名称与绑定的武器 ID 进入模拟配置哈希，目录随保留的规则记录跨越存档边界。存档会记录构建能力标记，无法在另一模式下加载。

`RadHasOwner` 与 `RadHasInvoker` 决定辐射区伤害的归属。`RadSiteExt::CreateInstance` 仅在绑定类型要求时，把起爆弹丸的阵营与发射者复制到辐射区；合并时保留现有辐射区的副本；每次 Foot 伤害调用都把二者传给 `ReceiveDamage`——阵营作为来源阵营（原生结盟与记功规则），发射者作为来源对象。未设这两个标志的类型不保留任何一方，其辐射对所有阵营都按中立处理。

在 Phobos 构建中，建筑通过 `BuildingClass_AI_Radiation @ 0x0043FB23` 承受辐射，该分支紧随 `0x0043FB20` 处的运行状态边缘采样。它每帧对每座存活建筑、在其地基单元格上运行：把每个单元格的辐射区按绑定类型分组，将各类型的等级合计钳制到其 `RadLevelMax`，再通过该类型自己的弹头把 `RadLevelFactor` 施加到建筑。共享门槛是 `RadApplicationDelay.Building`；默认值 `0` 表示“跳过”，所以原版规则下建筑即使具备该能力也免疫，mod 需设置延迟才会启用。免疫建筑、超时空移出与时间状态会跳过该分支，类型的弹头 Verses 仍决定伤害。Phobos 的钩子会检查每个辐射区的 `RadBuildingDamageMaxCount` 计数器，却从不递增它，因此该键在那边没有可观察效果，在这里也没有。

`RadSiteWarhead.Detonate` 把辐射区的 Foot 伤害改为在目标处引爆弹头，而不是直接调用 `ReceiveDamage`，于是弹头自身的 `CellSpread`、Verses 与效果会作用于受害者周围。`RadSiteWarhead.Detonate.Full` 选择 `WarheadTypeExt::DetonateAt` 形式，后者会播放普通的爆炸动画与闪光；不设它时，辐射区执行 `DamageAreaWithTarget` 所用的裸区域调用。弹头无法解析的辐射区在两种形式下都不造成伤害，与原生在弹头缺失时跳过一致。

## 残留

建筑辐射目前使用中立的直接接收器。该功能不加载 Phobos DLL，也不构成完整的 mod 兼容。
