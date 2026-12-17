---
layout: default
title: "Phobos 火焰子动画与碎片水面撞击行为"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 火焰子动画与碎片水面撞击行为

每个 VERA20K 构建都包含这些 Phobos 功能。下列任意键或 `[General] Phobos=yes`
都会打开本局的 Phobos 开关。开关关闭时，`Scorch=`/`Flamer=` 动画不会生成火焰子动画，
弹跳物落地仍走原版流程，`ExtraShadow=`、`Warhead.Detonate=` 与 `ExplodeOnWater=`
均被忽略。

```ini
[Animation]                                  ; artmd.ini，任意 AnimType
ConstrainFireAnimsToCellSpots=true           ; 布尔值
FireAnimDisallowedLandTypes=                 ; 可空 LandTypeFlags；Scorch 默认 Water,Rock,Beach,Ice，其余默认 none
AttachFireAnimsToParent=                     ; 可空布尔值；默认继承 Scorch=
SmallFireCount=                              ; 可空整数；默认 1 + Flamer
SmallFireAnims=                              ; 动画列表；默认 [AudioVisual] SmallFire
SmallFireChances=                            ; 浮点列表；Flamer 默认 0.5,1.0，Scorch 默认 1.0,1.0
SmallFireDistances=                          ; 浮点格数列表；Flamer 默认 0.25,0.625，Scorch 默认 0
LargeFireCount=1                             ; 整数；默认 1
LargeFireAnims=                              ; 动画列表；默认 [AudioVisual] LargeFire
LargeFireChances=0.5                         ; 浮点列表；默认 0.5
LargeFireDistances=0.4375                    ; 浮点格数列表；默认 0.4375
ExplodeOnWater=false                         ; 布尔值；默认 no
Warhead.Detonate=false                       ; 布尔值；默认 no
WakeAnim=                                    ; 动画列表；默认 [General] Wake
SplashAnims=                                 ; 可空动画列表；默认 [CombatDamage] SplashList
SplashAnims.PickRandom=false                 ; 布尔值；默认 no
ExtraShadow=true                             ; 布尔值；默认 yes
```

火焰相关键接管 Phobos 在 `AnimClass::Middle` 中调用的 `SpawnFireAnims`
（`src/Ext/Anim/Body.cpp`，钩子 `0x00425060`）。`FireAnimDisallowedLandTypes`
接受 `none` 或逗号分隔的 `clear`、`road`、`water`、`rock`、`wall`、`tiberium`、
`beach`、`rough`、`ice`、`railroad`、`tunnel`、`weeds`；未知词项保留原值。
`Scorch=yes` 动画默认禁止水面、岩石、海滩和冰面，`Flamer=yes` 动画默认为 `none`。

`SpawnFireAnims` 在入口按值复制一份 Scenario RNG：各组的概率、动画列表抽取与子动画循环次数从该局部副本抽取，Flamer 的 SmallFire 与 LargeFire 共用同一副本；`GetRandomCoordsNear`、子动画构造以及 `SetAnimOwnerHouseKind` 的随机所属选择仍使用全局 Scenario RNG。

当启用 Phobos 的动画在 `AnimClass::Middle` 触发且高度低于地面 30 lepton 以上、
其绝对坐标所在格的地形未被禁止时：

- `Flamer=yes` 先执行 SmallFire 组，再执行 LargeFire 组；仅 `Scorch=yes` 的动画只执行
  SmallFire 组。
- 每组数量为 `SmallFireCount`（未设置时为 `1 + Flamer`，即火焰动画默认 2）与
  `LargeFireCount`（默认 1）。VERA 将数量限制在 0..64，避免异常值卡死对局。
- 无论概率来自自定义列表还是默认值，每次循环都会消耗一次 `RandomDouble()`；
  `chance >= 随机值` 时生成子动画。`Chances`/`Distances` 数量不足时重复列表最后一项。
  距离单位为格（乘以 256 lepton），距离为 0 时既不进行散布抽取，也不执行
  `ConstrainFireAnimsToCellSpots=`；距离大于 0 时调用 `MapClass::GetRandomCoordsNear`，
  若启用约束则再选格内步兵子位置（`PickInfantrySublocation(..., true)`）。
- `SmallFireAnims`/`LargeFireAnims` 中未在 `[Animations]` 声明的名称会被丢弃；
  没有有效名称时回退到 `[AudioVisual] SmallFire=`/`LargeFire=`（单个动画）。若解析后为空
  且全局回退也未设置，则不生成任何动画。
- 子动画使用绘制标志 `0x600`、循环次数 `RandomRanged(1, 2)`，经
  `SetAnimOwnerHouseKind` 继承母动画所属，并复制母动画的 Phobos invoker 与 invoker house。
  `AttachFireAnimsToParent`（默认继承 `Scorch=`）在母动画有 owner object 时把子动画附加到
  该 owner object。`SetAnimOwnerHouseKind` 按动画的 `MakeInfantry`/`MakeInfantryOwner`
  或 `CreateUnit`/`CreateUnit.Owner` 规则选择所属，并应用所属重映射，除非
  `CreateUnit.RemapAnim=no`。

水面与爆炸相关键用于 Phobos `AnimExt::HandleDebrisImpact`（钩子 `0x00423CC7`）以及额外
地面阴影钩子（`0x00423365`），在弹跳物或流星动画落地时生效：

- 陆地落地、桥面以上落地，或设置 `ExplodeOnWater=yes` 的水面落地，会在存储坐标
  `Location` 处释放动画的 `Warhead=`，范围伤害取 `Damage=`。`Warhead.Detonate=no`
  时按普通范围伤害加闪光处理（`MapClass::DamageArea` 与
  `MapClass::FlashbangWarheadAt`），来源为落地动画的所属；`Warhead.Detonate=yes`
  时经 `WarheadTypeExt::DetonateAt` 完整释放，不要求 `Bright=`。`DetonateAt` 不传入
  来源所属（`nullptr`），因此 Ares 的 `AffectsOwner`/`AffectsAllies` 不会豁免落地所属
  自身或盟友的单位；Voxel 碎片的 `Warhead.Detonate=yes` 路径同样如此。之后若设置了
  `ExpireAnim=` 则以绘制标志 `0x2600`、z-adjust 0 生成，所属从落地所属经
  `SetAnimOwnerHouseKind` 解析。
- 未设置 `ExplodeOnWater=` 的水面落地不释放弹头，也不生成 `ExpireAnim`。`SplashAnims`
  缺失或为 `<default>` 时使用 `[CombatDamage] SplashList=`；其他任何值（包括 `<none>` 或
  全部名称无法解析的列表）都会以解析后的自定义列表整体替换全局列表。
  `SplashAnims.PickRandom=yes` 在该列表中随机抽取下标，否则流星取最后一项、其他取第一项。
  水花下标先于尾流选择抽取。
- `WakeAnim` 是解析后的动画列表：列表非空时随机选一项，否则非流星播放
  `[General] Wake=`，流星不播放尾流。尾流与水花都在存储坐标 `Location` 以绘制标志 `0x600`
  生成，先尾流后水花，所属来源为落地动画的所属（`AnimExt::GetOwnerHouse`，当
  `AnimClass::Owner` 未设置时回退到 owner object 的所属），再经
  `SetAnimOwnerHouseKind` 解析。
- `ExtraShadow=no` 仅隐藏绘制在普通动画本体之前的 `HasBounce`/`HasExtras` 地面阴影，
  不影响动画自身的 `Shadow=` 通道。Phobos 关闭时该阴影始终显示。