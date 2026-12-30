---
layout: default
title: "可选的 Phobos 自定义辐射类型"
lang: zh-CN
---

# 可选的 Phobos 自定义辐射类型

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

开启 Phobos 开关后，会注册 `[RadiationTypes]`，允许物体武器用 `RadType=` 绑定，并读取各类型的辐射键。关闭开关时保留原有的单一全局 `[Radiation]` 配置。

每个武器的 `RadType=` 指定一个 `[RadiationTypes]` 条目；名称缺失或为空时绑定默认的 `Radiation` 条目，后者读取原版 `[Radiation]` 节。未列出的名称会作为独立类型创建，参数取全局值，与 Phobos 的 `FindOrAllocate` 读取一致；武器 `RadType=` 还会在逐类型读取前加入目录，因此即使 `[RadiationTypes]` 从未列出它，它自己的 `[Name]` 节也会生效。长于 Phobos 的 31 字节 `Name[32]` 载荷的名称会以完整拼写作为辐射区身份，因此即使前缀与某个填满载荷的已列名称相同，也仍是不同类型。每个键都可留空：省略的键回退到全局值，因此后续规则层省略某键时会保留更早层的读取结果。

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

绑定类型掌管辐射区的生命周期（`RadDurationMultiple`）、衰减节奏（`RadLevelDelay`）、光照（`RadLightDelay`、`RadLightFactor`、`RadTintFactor`、`RadColor`）、创建时的等级钳制（`min(RadLevel, RadLevelMax)`），以及 Foot 承受的伤害：各单元格的等级按绑定类型分组，每种类型的辐射区通过该类型自己的 `RadSiteWarhead`，施加 `min(level, RadLevelMax 的剩余份额) × RadLevelFactor`。`UseGlobalRadApplicationDelay` 为 false 时，各类型用自己的 `RadApplicationDelay` 为其辐射区把关，而不是共享的全局门槛。未列名的 `RadSiteWarhead` 会按 Phobos 的构造默认值分配一个 `Damage=0`、无效果的弹头，因此拼写错误不会继承真正的 `[Radiation]` 弹头，辐射区也仍能解析到有效类型句柄。

第二次起爆只有在中心、范围、绑定类型和发射者都一致时才会并入现有辐射区；否则即使中心相同也会成为独立辐射区。每个单元格按辐射区各保留一份整数贡献，因此同一格的同类型多个来源会相加，不同类型则分别结算伤害。这与原版不同：原版会把同一中心的每次起爆都并入一个辐射区，单元格总值再乘以一次全局 `RadLevelFactor`；依赖该行为的 mod 可能需要重新调整数值。每个辐射区的贡献会进入模拟状态哈希和存档。中心落在图外的起爆不会创建辐射区，也不会消耗辐射区 ID，与原生建站前的 `MapClass::IsWithinUsableArea` / `TryGetCellAt` 检查一致。

并入时增加 `min(RadLevel, RadLevelMax - 辐射区剩余等级)`，因此对已衰减的辐射区再次起爆会将其补到上限。部署后的辐射工兵要等自己的辐射区消失才会再次开火，而不是像原版那样低于其武器 `RadLevel` 的三分之一就开火。同时启用 Ares 时，所在格只要还有剩余等级就不开火；只启用 Phobos 时，起始等级就低于这三分之一的辐射区不会拦住它。

`RadColor` 经辐射区的光照进入战场，而启用 Phobos 开关后地形不再参与。原版 `RadSiteClass::Activate` 在 `Scenario+1258 == SNOW1`（`RadSite65B5EA..65B684`）时把红、蓝通道替换为有符号 -128，因此原版辐射区在雪地地图上颜色取自地形。Phobos 从不运行那段代码：它用 `RadSiteExt::CreateLight` 替换整个激活过程，只按绑定类型的 `RadColor` 着色——三个通道都算，`min((1000 * channel / 255) * RadTintFactor, 2000)`——`Ext/RadSite` 里没有任何地形判断。因此 `RadColor=255,0,255` 的类型在任何场景（包括雪地）都是紫色；未启用该开关的游戏保留原版替换。

保留的规则注册表持有有序目录；类型的规范名称、所有会影响玩法的全局辐射参数、武器 `RadType=` 与 `RadLevel=` 以及绑定的武器 ID 进入模拟配置哈希，目录随保留的规则记录跨越存档边界。此前写入的存档保存的是原版按中心索引的辐射区，载入时会为它们分配身份；Phobos 启用后的存档则直接保存按身份索引的辐射区与每格贡献。两种形态都能载入同一个世界。

`RadHasOwner` 与 `RadHasInvoker` 决定辐射区伤害的归属。`RadSiteExt::CreateInstance` 仅在绑定类型要求时，把起爆弹丸的阵营与发射者复制到辐射区；合并时保留现有辐射区的副本；每次 Foot 伤害调用都把二者传给 `ReceiveDamage`——阵营作为来源阵营（原生结盟与记功规则），发射者作为来源对象。未设这两个标志的类型不保留任何一方，其辐射对所有阵营都按中立处理。

启用 Phobos 开关时，建筑通过 `BuildingClass_AI_Radiation @ 0x0043FB23` 承受辐射，该分支紧随 `0x0043FB20` 处的运行状态边缘采样。它每帧对每座存活建筑、在其地基单元格上运行：把每个单元格的辐射区按绑定类型分组，将各类型的等级合计钳制到其 `RadLevelMax`，再通过该类型自己的弹头把 `RadLevelFactor` 施加到建筑。共享门槛是 `RadApplicationDelay.Building`；默认值 `0` 表示“跳过”，所以原版规则下建筑即使开关开启也免疫，mod 需设置延迟才会启用。免疫建筑、超时空移出与时间状态会跳过该分支，类型的弹头 Verses 仍决定伤害。`RadBuildingDamageMaxCount` 限制单次建筑 AI 结算中一个辐射区最多对建筑造成多少次已接受的伤害，所有地基单元格共享该计数；默认 `-1`（不限），每次结算重新计数。当前 Phobos 检查该计数器却从不递增；VERA 按文档意图执行该上限。

单位被辐射直接伤害击杀时，会跳过该帧的移动；已在沉没、或正在坠落且没有被磁电坦克吊着的单位除外。军犬等设有 `NotHuman=yes` 的步兵在播放死亡动画时仍可保持活动。如果致命伤害来自 `RadSiteWarhead.Detonate=yes` 的爆炸，即使它们在同一帧中先受过一次非致命的直接伤害，也仍会走这一步。

`RadSiteWarhead.Detonate` 把辐射区的 Foot 伤害改为在目标处引爆弹头，而不是直接调用 `ReceiveDamage`，于是弹头自身的 `CellSpread`、Verses 与效果会作用于受害者周围。`RadSiteWarhead.Detonate.Full` 选择 `WarheadTypeExt::DetonateAt` 形式，会走到
`BulletExt::Detonate`，执行普通的爆炸动画与闪光；其动画与一枚非 `Inviso` 的已发射
Bullet 一样，走相同的 Phobos `AnimList`/`SplashList` 选择、`Conventional.IgnoreUnits`
门槛、`CreateAll`、`Scatter*`、`CreationInterval`、`PlayAnimAboveSurface`/
`PlayAnimUnderground` 与 `AnimZAdjust` 尾部，爆点取受害者坐标，调用方 House 取
施放方 House。不设它时，辐射区执行 `DamageAreaWithTarget` 所用的裸区域调用；即使弹头 `CellSpread=0`，普通扫描漏掉预定目标时也会把它作为直接受击者补入，并照常执行逐目标 `DetonateOnOneUnit` 的暴击与 AttachEffect。未列名的 `RadSiteWarhead` 解析为构造默认弹头，而不是真正的 `[Radiation]` 弹头。

畸形数据可能让辐射区寿命变成零；寿命短于一次 `RadLevelDelay` 的合法短寿命辐射区也可能得到零等级步数。VERA 保证外部数据不会让游戏停止：零寿命辐射区不发布光照并在下一帧退役，等级步数为零的衰减直接清零单元格而不做除法。原生代码中，零寿命的光照淡出会在有符号 IDIV 上除以零，而 Phobos 的等级步数衰减用浮点数除以 `LevelSteps`。

Phobos 的 `CellExt::RadLevels` 是 `std::vector<RadLevel>`，随每个辐射区激活依次追加，因此单元格的类型分组按辐射区创建顺序建立。VERA 用按稳定辐射区 ID（按创建顺序分配）排序的有序映射保存每格辐射区，所以分组执行顺序一致；每组内的等级钳制与逐辐射区伤害不变。

该功能不加载 Phobos DLL，也不构成完整的 mod 兼容。
