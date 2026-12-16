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
游戏中生效（`src/rules/kratos_switch.rs`）。卧倒射击点取自规则、模式和地图覆盖后的最终步兵 Image，其 ART 键随处理后的规则一起保存；专属 AnimType ART 键（`Damage.InitDelay`、`Damage.KillByCreater`、`Warhead.PlayAnim`、`Weapon.AllowDamage`）在规则投影之后安装 ART 注册表时读取，只要 `[General] Kratos=` 和启动设置没有直接决定开关，它们仍可让 Auto 启用；启动规则也会扫描固定的 ART 快照，使联机规则摘要和规则部件在对局安装 ART 注册表前就采用同一答案。开关结果存入规则集，所以存档、回放和联机中的每一方都能从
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

## 卧倒射击点

Kratos PP v0.2.4 会调整最终规则为 `Fearless=no` 的步兵的枪口坐标。下面三个键应写在步兵最终
`Image=` 对应的 ART 段中。任意一个都能让 Auto 启用 Kratos。

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

三个数依次表示前后、左右和高度偏移，单位是 lepton。站立时读取主武器或副武器对应的站姿坐标。
卧倒坐标省略时，沿用站姿的前后和左右偏移，高度取 20。达到精英等级后，即便仍在使用普通武器，
也会采用精英坐标。

精英副武器是个特例。v0.2.4 在两种姿态下都读取 `EliteSecondaryFireFLH`，显式填写的高度在卧倒时
仍然生效。省略该键时，卧倒采用 `SecondaryFireFLH` 的前后和左右偏移，高度取 20。
`EliteSecondaryCrawlingFLH` 在此版本中无效。这些设置只作用于武器槽 0 和 1。
[上游 ART 读取代码](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA 按射手自身的姿态计算枪口位置，弹丸起点、枪口动画和开火音效都使用这一坐标。
同类型步兵可以独立站立或卧倒。[上游姿态和等级判定](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)

## 只打空中的抛射体

在 `[ProjectileType]`（抛射体类型）段写 `AAOnly=yes`，该抛射体就拒绝朝不在空中的目标开火：

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos 把这个检查放在 `TechnoClass_CanFire` 钩子（`0x6FC339`，拒绝时返回 `0x6FCB7E` =
ILLEGAL）：三者同时成立才拒绝——目标不在空中；开火者的 `LandTargeting` 不为 `1`（即 `Land_Not_OK`，
原版对陆地目标本就拒绝）；抛射体带 `AA=yes`。没有 `AA=yes` 时该键不起作用，与 Kratos 一致
（[源码](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)）。

VERA 把这个键读进 `ProjectileType::aa_only`，在 `sim::combat::fire_error` 里与同一个钩子的
Phobos、Ares 分支并列判定。它只是原版已有类型上的一个开关，所以放在该类型的读取器里，
而不是单独开一个模块。

## 武器金钱门控

在 `[WeaponType]` 写 `NoMoneyNoTalk`，开火阵营的资金不够就无法开火；写负数则是「钱太多就不
打」，超过该数值的绝对值时拒绝：

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

同一段写 `DontNeedMoney=yes` 跳过该检查。数值在每次请求开火时读取，所以阵营攒够钱后下一次
尝试就能开火。

Kratos 在 `TechnoStatus::CanFire_CheckWeapon` 里做这件事，运行于 `TechnoClass::CanFire`
钩子（`0x6FC339`，拒绝返回 `0x6FCB7E` = ILLEGAL），并且它的 AE 也能提供该数值
（`src/Ext/TechnoType/Status/CanFireCheck.cpp`）。VERA 在 `kratos_read` 里读取这两个武器键，
并在 `sim::combat::fire_error` 中与同一钩子的其它分支并列判定。提供数值的 AttachEffect 尚未
移植：只认武器自己写的键。

## 动画伤害接管

`[CombatDamage] AllowAnimDamageTakeOverByKratos=`（默认 `yes`）让 Kratos 的动画伤害逻辑接管原版／Ares 的动画伤害路径；`AllowDamageIfDebrisHitWater=`（默认 `yes`）允许弹跳碎片动画落水时造成 Kratos 伤害。与 Phobos 同用时，Phobos 的 `0x423CC7` 落水钩子会跳过 `0x423CD5`，因此该落水伤害不会生效。

```ini
[CombatDamage]
AllowAnimDamageTakeOverByKratos=yes
AllowDamageIfDebrisHitWater=yes

[KRATOS_ANIM]
Damage=20
Damage.Delay=4
Damage.InitDelay=1
Damage.KillByCreater=yes
Warhead=HE
Warhead.PlayAnim=yes
Weapon=KRATOS_GUN
Weapon.AllowDamage=yes
```

在 `[AnimType]` 段里：

- `Damage=` 是动画伤害；`Damage.InitDelay=` 是首次伤害前的延迟（默认等于 `Damage.Delay`，设为 `0` 可在第一帧造成伤害）；`Damage.Delay=` 是每次伤害后的冷却（默认 `0`）。`Damage.Delay=` 和 `Weapon=` 与 Ares 的 AnimType 读取器共用，它们本身不会开启 Kratos；只写这两个键的 Kratos 游戏需要设置 `[General] Kratos=yes`（或在别处使用另一个 Kratos 键）。
- `Damage.KillByCreater=yes` 会在预更新中检查动画的所属／附着 Techno 是否死亡，对应 Kratos 的 `OnUpdate_Damage`：该处局部变量 `pCreater` 遮蔽了保存的击杀者，因此仅由所属关系（而非子弹等 `SetAnimCreater` 路径）获得创作者的动画在造成伤害时没有攻击者；由子弹钩子等显式写入的击杀者仍会获得击杀并使所属阵营随伤害传递，击杀者死亡后会被清空，后续伤害没有攻击者。默认 `no` 时死亡锁存初始即为真，且不记录击杀者。
- `Warhead=` 指定存在的弹头段并按范围伤害结算；`Warhead.PlayAnim=yes` 还会在命中格用默认 `AnimClass` 构造参数（`drawFlags 0x600`、`ZAdjust 0`、无 owner）播放该弹头的伤害动画。
- 存在 `Weapon=` 时走武器分支，不再走弹头分支；`Weapon.AllowDamage=yes` 使用武器伤害而非 `Damage=`。武器必须已经存在于规则注册表中（Ares 规则读取方式下写在 `WeaponTypes` 中，或已被某个 TechnoType 武器槽引用）；找不到武器或武器没有弹头时会警告并且不造成伤害，没有 Projectile 时警告但仍会重新开始 `Damage.Delay` 计时。
- 子弹弹头动画与死亡碎片会继承子弹的来源阵营与创建者，因此它们造成的 Kratos 伤害保留攻击者。

帧伤害钩子为 `0x424513`（`AnimClass::AI`，返回 `0x42464C`），预更新钩子为 `0x423AC0`，弹跳落地钩子为 `0x423CD5`（水面）和 `0x423E7B`（干地）。实现位于 `src/sim/anim_class/kratos_damage.rs`；每个动画的计时器和创建者状态是持久存档字段，仅在非默认时写入哈希标记。

残差：`0x423CD5` 的 Kratos 自定义落水尾流／水花选择尚未移植，VERA 在 Kratos 伤害后仍使用原版尾流和 `SplashList=` 表现（与 Phobos 同用时因 Phobos 的 `0x423CC7` 钩子跳过 `0x423CD5`，整段落水钩子都不执行）。Kratos 开启时会跳过 Phobos 的子弹弹头多动画路径只创建一个动画，VERA 也是如此。预更新计时器／创建者状态只在动画类型是伤害候选时运行，因此通过 `Next=` 从非候选动画切换成候选动画时，该状态从新类型第一次更新才初始化，而不是从创建时开始。

## 允许 AI 攻击友军

`[CombatDamage] AllowAIAttackFriendlies=`（布尔值，默认 no）会让电脑阵营在
`TechnoClass::AI_Update` 中不再强制清掉友军目标。它不会让索敌扫描主动选择友军，只是让已经
选中的友军目标保留下来。

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos 在 `CombatDamageData` 中定义该值（`src/Ext/Common/CommonStatus.h`，默认 false），并在
`0x6FA45D` 钩住 `TechnoClass_Update_NotHuman_ClearTarget_Stand`
（`src/Hooks/StandExtHook.cpp`）。开关开启时跳到 `0x6FA472`，跳过电脑阵营友军目标丢弃末尾的
`Assign_Target(NULL)`（`0x006FA30C..0x006FA46C`）。VERA 在 `rules::kratos_ai_attack_friendlies`
中读取该键（位于 `kratos_read` 内，因此 Auto 下其存在会启用 Kratos），并在
`world::techno_ai::allied_target_drop_step` 中跳过丢弃步骤。同一钩子里的 Kratos Stand
条件尚未移植。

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
- 只打空中的抛射体（`AAOnly`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 武器金钱门控（`NoMoneyNoTalk`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/TechnoType/Status/CanFireCheck.cpp`。
- 动画伤害接管（`AllowAnimDamageTakeOverByKratos`、`Damage.*`、`Warhead.PlayAnim`、
  `Weapon.AllowDamage`）— **双杀步枪（ChrisLv_CN）**，`src/Ext/AnimType/AnimStatus.cpp`、
  `src/Ext/Helper/Status.cpp`、`src/Hooks/AnimExtHook.cpp` 与 `src/Hooks/BulletExtHook.cpp`。
- 允许 AI 攻击友军（`AllowAIAttackFriendlies`）— **双杀步枪（ChrisLv_CN）**，
  `src/Ext/Common/CommonStatus.h` 与 `src/Hooks/StandExtHook.cpp`。

## VERA20K 移植署名

各扩展功能的 Rust 移植由 VERA20K 贡献者以合并的 pull request 完成；下面用 GitHub 用户名
标注每个链条对应的合并 PR 作者：

- **1372704087** — Kratos 的逐局开关、卧倒射击点（`CrawlingFLH`）、只打空中的抛射体
（`AAOnly`）、武器金钱门控（`NoMoneyNoTalk`）、动画伤害接管与允许 AI 攻击友军（`AllowAIAttackFriendlies`）。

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
