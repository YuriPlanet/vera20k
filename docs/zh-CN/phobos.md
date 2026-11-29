---
layout: default
title: "可选的 Phobos 兼容性"
lang: zh-CN
---

# 可选的 Phobos 兼容性 <a id="optional-phobos-compatibility"></a>

[English](../phobos.md) · **简体中文** · [Deutsch](../de/phobos.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA20K 可以为某些 Phobos 扩展构建部分 Rust 原生支持。它不加载 Phobos DLL，并且不支持一般 mod。

## Phobos开关 <a id="the-phobos-switch"></a>

其中四个扩展存在于每个版本中，发布版本中也是如此，并且在其规则、模式或地图持有其关键之一的游戏中进行游戏。这样的键会为该游戏打开 Phobos，就像加载 Phobos.dll 一样，并且游戏的日志将其命名为，例如`Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`。 `AllowParallelAIQueues`（Ares也读取该内容）不会打开这两个扩展。零售数据没有这样的密钥，因此零售游戏就像原始游戏一样进行。一次保存、一次回放以及在线比赛中的每个玩家都从相同的规则、模式和地图中得出相同的答案（[Networking](Networking.md)）。这四个是：

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [AI spare power](phobos-power-surplus.md)
- [Target zone scan](phobos-target-zone.md)

其余的需要使用 `phobos` 功能进行构建，该功能在每场游戏中都扮演 Phobos：

```sh
cargo run --release --bin vera20k --features phobos
```

该功能独立于 Ares 和 NPatch：Phobos 构建两者都不需要。每个版本都包含 Ares，游戏数据会打开它 ([Ares](ares.md))，Phobos 与 NPatch 结合为 `--features phobos,npatch`。当 Ares 运行或编译其他功能时，每个已实现的 Phobos 链都必须保持工作 — 兼容性规则和接触一个本机站点的两个扩展的模式位于 [NPatch placeholder](npatch.md#cross-extension-compatibility) 中。

Phobos 版本在比赛期间的窗口标题、启动日志和战术视图右上角绘制的版本描述中标识自己。该描述是 Phobos 自己的文本：产品名称、版本和构建类型警告与 `Phobos.version.h` 派生它们完全相同，因此 Phobos 构建会打印

```
Phobos v0.5.0.0-alpha1. Please test the build before shipping.
```

黑底红字，距离视图右边缘十个像素 — 与 Phobos 的 `GScreenClass::DrawText` 钩子相同的字符串、位置和颜色。保存保留构建功能，并且无法在其他模式下加载，即使具有相同的零售 INI。

支持的扩展：

- [Custom radiation types](phobos-custom-radiation.md)
- [Shields](phobos-shields.md)（伤害吸收、护盾条、护盾色调、破坏、重生和自我修复）
- [Custom ore spawners](phobos-ore-spawners.md)
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [Ore-stage animation hiding](phobos-hide-if-no-ore-threshold.md)
- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Digital display](phobos-digital-display.md)（健康栏附近的数字健康/弹药/货物/计时器值）
- [Placement preview](phobos-placement-preview.md)（放置时构建艺术品和网格半透明）
- [Sidebar positions](phobos-sidebar-gdi.md)（每侧 GDI/NOD 侧边栏坐标）
- [Infantry auto deploy](phobos-infantry-auto-deploy.md)（`InfantryAutoDeploy` 用于类似 AI GI 的步兵）
- [Fly wobble switch](phobos-fly-no-wobbles.md)（`FlyNoWobbles` 代表 `Locomotor=Fly`，每种类型和全局）
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md)（排队建筑物并在放置后开始下一个）
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)（最后一站销售/狩猎切换和 MCV 部署重组）
- [Parallel AI queue limits](phobos-parallel-ai-queues.md)（按类别和按类型的 AI 克隆禁止）
- [AI spare power](phobos-power-surplus.md)（`[AI] EnablePowerSurplus`在AI基地规划中保留`PowerSurplus`备用电力）
- [Target zone scan](phobos-target-zone.md)（`TargetZoneScanType`让狩猎单位在其移动区域外挑选目标）
- [Unlimited skirmish colours](phobos-skirmish-unlimited-colors.md)（生成器颜色索引可寻址任何`[Colors]`条目）
- [Superweapon sidebar](phobos-superweapon-sidebar.md)（左边缘超级武器客串、切换和位置热键）
- [Prone movement speed](phobos-prone-speed.md)（`ProneSpeed` 用于爬行和非爬行俯卧步兵）
- [Type select for buildings](phobos-building-type-selectable.md)（`BuildingTypeSelectable` 适用于每种建筑类型）
- [Timer blink colour](phobos-timer-blink-color.md)（`[AudioVisual] TimerBlinkColorScheme=` 命名 `[Colors]` 条目）
- [Missing cameo](phobos-missing-cameo.md)（`[AudioVisual] MissingCameo=` 适用于没有客串艺术的类型）
- [Power plant enhancers](phobos-power-plant-enhancer.md)（`PowerPlantEnhancer.*`输出增强、`PowerPlant.DamageFactor`和放置范围环）
- [Warhead self-damage](phobos-allow-damage-on-self.md)（每个弹头`AllowDamageOnSelf`和全球，以及机载`DamageSelf`修复）
- [Projectile gravity](phobos-projectile-gravity.md)（每个射弹类型`[Projectile] Gravity=`）
- [Warhead decloaking](phobos-decloak-damaged-targets.md)（`DecloakDamagedTargets` 每个弹头和全局）
- [Airstrike flare](phobos-airstrike-flare.md)（`LaserTargetColor` 和 `AirstrikeLineColor` 每个 TechnoType，以及线条深度修复）
- [AttachEffect](phobos-attach-effect.md)（`[AttachEffectTypes]`目录、弹头和TechnoType附加列表、统计乘数、色调、丢弃条件、过期/复仇/反射武器和武器侧门）
- [Critical hits](phobos-critical-hit.md)（每个弹头`Crit.*`机会，额外伤害，第二弹头和动画，`ImmuneToCrit`，等级能力）
- [Selection flash](phobos-selection-flash.md)（`[AudioVisual] SelectionFlashDuration`在`[Phobos] ShowFlashOnSelecting`后面）
- [Semantic locomotor aliases](phobos-locomotor-aliases.md)（`Locomotor=Drive` 以及大括号 CLSID 旁边的朋友）
- [Airstrike target eligibility](phobos-airstrike-targets.md)（每个技术类型`AllowAirstrike`，每个弹头`AirstrikeTargets`，以及非建筑物的物体目标）

## 原始项目和作者 <a id="original-project-and-authors"></a>

VERA20K 在 Rust 中实现了该行为。它不会加载 `Phobos.dll`、导入 Phobos C++ 源代码或重新分发 Phobos 二进制文件；这些页面引用的本地身份是每页中指定的Phobos来源。

该产品包括由 Phobos 开发人员开发的软件。

Phobos 由 **Belonit** (Gluk-v48) 和 **Kerbiter** (Metadorius) 于 2020 年创立，并由 [Phobos Developers](https://github.com/Phobos-developers/Phobos#credits) 开发：

- 维护者：**Kerbiter**（领导）、**Starkku**（联合领导）、**CrimRecya**、**ZivDero**、**Ollerus**、**NetsuNegi**、**TaranDahl** 和 **Noble_Fish**（也是文档和分类）。
- 分类：**FlyStar** 和 **Fryone**。
- 不活跃的维护者：**Belonit**（前领导）、**Uranusian**（也是中国社区大使）、**secsome**、**Otamaa**、**FS-21**、**Morton** 和 **Trsdy**。

此处移植的功能源自：

- 自定义辐射类型 - **Otamaa**，他移植并修复了 **Ares 开发人员**未完成的 RadTypes 代码。
- 盾牌 - **天王星**、**secsome**、**Belonit**；护盾弹头改装**Starkku**；吸收/透过**莫顿**；重生动画和武器 **Ollerus**。
- 定制矿石生成器 - **Kerbiter**。
- 自定义收集动画 - **secsome**、**Uranusian**。
- 矿石阶段动画隐藏（`HideIfNoOre`阈值）- **Otamaa**。
- 超级武器技术门（`SW.AuxTechnos`、`SW.NegTechnos`、`SW.TechLevel`） - **NetsuNegi**；他们的建筑升级计数 - **NetsuNegi**、**Ollerus**。
- 数字显示 - **ststl**、**FlyStar**、**NaotoYuuki**、**Saigyouji**、**JunJacobYoung**、**CrimRecya**。
- 展示位置预览 - **Otamaa**、**Belonit**。
- 侧边栏 GDI/NOD 位置 - **Belonit**。
- 步兵自动部署 - **TaranDahl**。
- 飞行摆动开关 (`FlyNoWobbles`) - **Noble_Fish**。
- 居中暂停菜单背景 - **Starkku**。
- 未硬编码的计时器闪烁配色方案 - **Starkku**。
- 语义运动别名（`Locomotor=Drive` 等）- **Belonit**。
- 缺少客串 - **天王星**。
- 发电厂增强剂 - **secsome**、**NetsuNegi**（范围）、**Ollerus** (`MaxCount`)、**Trsdy** (EMP)。
- 发电厂损坏系数 - **Otamaa**、**Ollerus**。
- 构建生产队列 - **CrimRecya**。
- INI `$Include` / `$Inherits` - **莫顿**。
- 遭遇战 AI 解硬编码（最后一站销售/狩猎、MCV 部署重组）- **TaranDahl**。
- 并行 AI 队列禁止 - **Trsdy**、**NetsuNegi**（按类别）、**Starkku**（按 TechnoType）。
- 目标评估地图区域检查 (`TargetZoneScanType`) - **Starkku**。
- 无限的小冲突颜色 - **莫顿**。
- 超级武器侧边栏 - **NetsuNegi**、**CrimRecya**。
- 俯卧速度定制 - **TaranDahl**。
- 为建筑物输入选择 - **TaranDahl**（代码），**Ollerus**（文档）。
- 选择时闪烁 Technos - **Fryone**。
- 弹头自毁开关 (`AllowDamageOnSelf`) - **Starkku**；它和`DamageSelf` 的空中修复 - **NetsuNegi**。
- 射弹的自定义重力 - **secsome**。
- 弹头隐形切换 (`DecloakDamagedTargets`) - **Starkku**。
- 空袭照明弹视觉定制和修复 - **Starkku**。
- AttachEffect - **Starkku**，具有目标过滤 **Flactine** 和附加事件 606 **FS-21**。
- 暴击 - **Starkku**（逻辑）、**AutoGavy**（弹头暴击）和 **Trsdy**（护盾`ImmuneToCrit`）。

## VERA20K 移植积分 <a id="vera20k-porting-credits"></a>

Rust 移植是个人 VERA20K 的贡献； GitHub 用户名命名承载每个链的合并拉取请求：

- **1372704087** — 此处命名的Phobos链：护盾、自定义辐射类型、三个矿石链、超级武器技术门、数字显示、放置预览、侧边栏 GDI/NOD 位置、步兵自动部署、`FlyNoWobbles`、居中暂停菜单背景、建筑生产队列、小规模冲突 AI 解硬编码、并行 AI 队列禁止、无限小规模冲突颜色、超级武器侧边栏、俯卧速度、类型选择对于建筑物，计时器闪烁颜色，缺少客串，发电厂增强器，语义运动别名，选择闪光，`AllowDamageOnSelf`，`DecloakDamagedTargets`，弹丸重力，空袭照明弹颜色，带有暴击链的 AttachEffect 以及 `$Include`/`$Inherits` 原生钩子。
- **Krisztiaan** — 护盾伤害/恢复钩子排序修复。
- **CCDawn** — Phobos构建描述绘制在战术视图的右上角。

该项目的完整贡献者列表位于[Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md)。 VERA的包含和继承遍历也适应了ra2-mono的`IniFile`；参见[INI directives](ini-directives.md#source-mapping)。

简体中文：[扩展支持与原作者](zh-CN/credits.md)。
