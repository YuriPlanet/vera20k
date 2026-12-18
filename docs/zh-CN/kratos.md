---
layout: default
title: Kratos 扩展支持
lang: zh-CN
---

# Kratos 兼容

VERA20K 正在用 Rust 原生移植 [Kratos PP](https://github.com/ChrisLv-CN/KratosPP) ——
《尤里的复仇》的 C++ 扩展。和 Ares 一样，每个构建（包括发布构建）都内置此扩展。默认的 Auto 设置会根据游戏数据决定是否启用。

## Kratos 开关

当一局游戏的规则、美术（ART）、模式或地图里含有只有 Kratos 读取器才会读的键时，Kratos 在这局
游戏中生效（`src/rules/kratos_switch.rs`）。卧倒射击点取自规则、模式和地图覆盖后的最终步兵 Image，其 ART 键随处理后的规则一起保存；专属 AnimType ART 键（`Damage.InitDelay`、`Damage.KillByCreater`、`Warhead.PlayAnim`、`Weapon.AllowDamage`、`WakeAnimOnWater`、`ExpireAnimOnWater`）在规则投影之后安装 ART 注册表时读取，只要 `[General] Kratos=` 和启动设置没有直接决定开关，它们仍可让 Auto 启用；启动规则也会扫描固定的 ART 快照，使联机规则摘要和规则部件在对局安装 ART 注册表前就采用同一答案。开关结果存入规则集，所以存档、回放和联机中的每一方都能从
同一份文件得到同一答案。判定用的键会写入日志，例如
`Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`，模组作者据此能看出原因。

如果同一个键也被原版（stock）、Ares 或 Phobos 的读取器读过，它就不会开启 Kratos：Kratos 读取器
和 Phobos 一样复用这些读取器，而两个扩展都读的键对双方都不算数。原版数据里没有任何 Kratos 键，
所以原版对局的表现与原版游戏一致。

`RuleSet::kratos()` 就是 sim 和表现层读取的唯一答案。还没有任何已移植功能读取的 Kratos 键不会
开启开关，因此只往 INI 里加一个键本身不会改变游戏。

## Kratos 设置

Kratos PP 没有总开关：安装 `Kratos.dll` 就会启用它，连默认值一起。VERA 没有 DLL，因此开关沿用 NPatch 的三层：游戏数据总开关 `[General] Kratos=`、下方的启动设置，以及上面的自动键检测。

```ini
[General]
Kratos=yes
```

`[General] Kratos=` 是数据总开关。`yes` 即使没有 Kratos 键也按默认值启用 Kratos；`no` 即使有键也保持关闭；缺省时由键决定。该键只是普通读取，因此它本身的存在从不会开启 Kratos；当它作出决定时，日志会点名它。

选项界面的扩展页提供启动设置：VERA.INI 的 `[VERA] Kratos=Auto|On|Off`。

- **Auto**（默认）：由游戏数据决定（上面的键）。
- **On**：每局都启用 Kratos，因此只依赖 Kratos 默认值（比如卧倒时 `Z=20`）的模组，不写键也能拿到。
- **Off**：一律不启用；Kratos 键不生效，Kratos 模组按原版读。

模组也可以在 `mod.ini` 里写 `[Extensions] Kratos=yes`，让本次启动启用 Kratos，等同于模组自带该扩展；
玩家设置为 Off 时 VERA 会拒绝该模组，并提示如何重新开启。该设置和 Ares 的一样在启动时读取，
并随对局加载的规则一起保存，所以存档、回放和联机各方得到同一答案。

## 支持的功能

- [卧倒射击点](kratos-prone-firing-offset.md)（`PrimaryCrawlingFLH`、`ElitePrimaryCrawlingFLH`、`SecondaryCrawlingFLH`）
- [弹头赏金](kratos-warhead-payout.md)（`ShowMeTheMoney`）
- [只打空中的抛射体](kratos-aa-only-projectile.md)（`AAOnly`）
- [武器金钱门控](kratos-weapon-money-gate.md)（`NoMoneyNoTalk`、`DontNeedMoney`）
- [冻结类型](kratos-frozen-types.md)（`Wreck`）
- [动画伤害接管](kratos-animation-damage.md)（`AllowAnimDamageTakeOverByKratos`、`Damage.*`、`Weapon.*`、`Warhead.PlayAnim`）
- [允许 AI 攻击友军](kratos-ai-attack-friendlies.md)（`AllowAIAttackFriendlies`）
- [碎片落水、动画伤害与 VXL 碎片](kratos-debris-water-and-vxl.md)（`AllowDamageIfDebrisHitWater`、`WakeAnimOnWater`、`ExpireAnimOnWater`、`AllowMakeVoxelDebrisByKratos`）
- [移动建造节点](kratos-mobile-base-nodes.md)（`AllowUnitAsBaseNormal`、`AllowJumpjetAsBaseNormal`、`AllowStandAsBaseNormal`、`BaseNormal`、`EligibileForAllyBuilding`）
- [血量文字](kratos-health-text.md)（`HealthText.*`）
- [可建造范围](kratos-building-range.md)（`BuildingRange.Mode`、`BuildingRange.Color`、`BuildingRange.Dashed`、`BuildingRange.SHP`、`BuildingRange.ZeroFrameIndex`）
- [飞行器俯仰与子机起降朝向](kratos-aircraft-attitude.md)（`DisableAircraftAutoPitch`、`SpawnTakingOffDir`、`SpawnLandingDir`）
- [伤害数字](kratos-damage-text.md)（`DamageText.*`）
- [AttachEffectTypes](kratos-attach-effect.md)（`AttachEffectTypes`、效果键）

## 原作者与项目

VERA20K 用 Rust 重新实现行为，不加载 `Kratos.dll`，也不重新分发 Kratos 二进制；每个已移植的
功能都按代码旁注明的 Kratos 源码翻译。

本产品包含 Kratos PP 作者开发的软件。

[Kratos PP](https://github.com/ChrisLv-CN/KratosPP) 是 **DPKratos** 的 C++ 移植版，作者
**双杀步枪（ChrisLv_CN）**（开发者），策划 **艾木魁（M.Kenosis）**，测试 **冲冲冲14782**。
它构建在 **Xkein** 的 [DynamicPatcher](https://github.com/Xkein/YRDynamicPatcher) 之上，
并鸣谢 Ares 与 Phobos 的开发者。Kratos PP 以 LGPLv3 授权
（[许可证](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/KratosPP.txt)），
VERA20K 的 GPLv3 组合作品保留该许可证。

本页所述功能对应的原作者：

- 卧倒射击点（`CrawlingFLH`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/CrawlingFLH.cpp` 与 `CrawlingFLHData.h`。
- 弹头赏金（`ShowMeTheMoney`）— **双杀步枪（ChrisLv_CN）**，
  `src/Hooks/MapExtHook.cpp`。
- 只打空中的抛射体（`AAOnly`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 武器金钱门控（`NoMoneyNoTalk`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 冻结类型（`Wreck`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/Freeze.cpp` 与 `src/Hooks/TechnoExtHook.cpp`。
- 动画伤害接管（`AllowAnimDamageTakeOverByKratos`、`Damage.*`、`Warhead.PlayAnim`、
  `Weapon.AllowDamage`）— **双杀步枪（ChrisLv_CN）**，`src/Ext/AnimType/AnimStatus.cpp`、
  `src/Ext/Helper/Status.cpp`、`src/Hooks/AnimExtHook.cpp` 与 `src/Hooks/BulletExtHook.cpp`。
- 允许 AI 攻击友军（`AllowAIAttackFriendlies`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/Common/CommonStatus.h` 与 `src/Hooks/StandExtHook.cpp`。
- 碎片落水、动画伤害与 VXL 碎片（`AllowDamageIfDebrisHitWater`、`AllowAnimDamageTakeOverByKratos`、
  `WakeAnimOnWater`、`ExpireAnimOnWater`、`Weapon.AllowDamage`、`Warhead.PlayAnim`、
  `AllowMakeVoxelDebrisByKratos`）— **双杀步枪（ChrisLv_CN）**，
  `src/Hooks/AnimExtHook.cpp`、`src/Ext/AnimType/AnimStatus.cpp`、`src/Ext/AnimType/AnimDamageData.h`、
  `src/Hooks/TechnoExtHook.cpp`、`src/Hooks/BulletExtHook.cpp`
  与 `src/Ext/Common/ExpandAnimsManager.cpp`。
- 移动建造节点（`AllowUnitAsBaseNormal`、`AllowJumpjetAsBaseNormal`、
  `AllowStandAsBaseNormal`、`BaseNormal`、`EligibileForAllyBuilding`）—
  **双杀步枪（ChrisLv_CN）**，`src/Ext/TechnoType/BaseNormalData.h`、
  `src/Ext/TechnoType/BaseNormal.cpp` 与 `src/Hooks/MapExtHook.cpp`。
- 血量文字（`HealthText.*`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/HealthTextData.h`、`src/Ext/TechnoType/HealthText.cpp`、
  `src/Ext/Common/PrintTextData.h`、`src/Ext/Common/PrintTextManager.cpp`
  与 `src/Hooks/TechnoExtHook.cpp`。
- 可建造范围（`BuildingRange.*`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/BuildingRangeData.h` 与 `src/Hooks/MapExtHook.cpp`。
- 伤害数字（`DamageText.*`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/DamageTextData.h`、`src/Ext/TechnoType/DamageText.cpp`、
  `src/Ext/Common/PrintTextData.h`、`src/Ext/Common/PrintTextManager.cpp`、
  `src/Hooks/TechnoExtHook.cpp` 与 `src/Hooks/GScreenHook.cpp`。
- AttachEffectTypes 核心与部分效果模块 — **双杀步枪（ChrisLv_CN）**，
  `src/Ext/EffectType/AttachEffectData.h`、`src/Ext/ObjectType/AttachEffect.cpp`、
  `src/Ext/Helper/Finder.cpp`、`src/Ext/Helper/Weapon.cpp`、
  `src/Ext/EffectType/Effect/ImmuneEffect.cpp`、`DamageSelfEffect.cpp` 与
  `src/Ext/StateType/State/DestroySelfState.cpp`。

## VERA20K 移植署名

各扩展功能的 Rust 移植由 VERA20K 贡献者以合并的 pull request 完成；下面用 GitHub 用户名
标注每个链条对应的合并 PR 作者：

- **1372704087** — Kratos 的逐局开关、卧倒射击点（`CrawlingFLH`）、
  弹头赏金（`ShowMeTheMoney`）、只打空中的抛射体（`AAOnly`）、武器金钱门控
  （`NoMoneyNoTalk`）、冻结类型（`Wreck`）、动画伤害接管、允许 AI 攻击友军
  （`AllowAIAttackFriendlies`）、碎片落水与 VXL 碎片
  （`AllowDamageIfDebrisHitWater`、`WakeAnimOnWater`、`ExpireAnimOnWater`、
  `AllowMakeVoxelDebrisByKratos`）、移动建造节点（`Allow*AsBaseNormal`、非建筑的
  `BaseNormal`/`EligibileForAllyBuilding`）、血量文字（`HealthText.*`）、
  可建造范围（`BuildingRange.*`）和 AttachEffectTypes 核心。

## 添加一个功能

已移植的功能把它的键放在 `kratos_read` 里读取，这些读取会被标记为 Kratos 读取器；开关只统计没有
被其它读取器读到的键。键名、默认值和钳制值来自 Kratos PP 以及 Kratos 所钩子的 `gamemd.exe`，
不是凭清单猜的；原生地址写在 Rust 代码旁。没有该键的游戏保持原版路径。

### 一个功能一个模块

每项功能的键、默认值和判定都放在 `src/rules/<ext>_<feature>.rs`，测试放在同目录的
`<ext>_<feature>_tests.rs`。读取逻辑遵循 Kratos 对应的 `Read` 方法，模拟在用到该值时调用此模块的判定。

例如，`kratos_crawling_flh.rs` 对应 `Ext/TechnoType/CrawlingFLHData.h`。读取器把两组坐标写入
`WeaponOffsets.crawling` 和 `WeaponOffsets.elite_crawling`。`get_weapon_record` 通过借用这两个字段
的视图调用 `flh(slot, elite, prone)`。玩家存档的布局记录字段名、类型和顺序，因此这两个字段保留原来的
名称、类型和顺序。

类型数据保存在共享的 `RuleSet` 中，即使场上有两万个单位，同一类型的单位也共用一组偏移量。
