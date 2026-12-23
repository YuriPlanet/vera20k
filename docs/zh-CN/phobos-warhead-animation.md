---
layout: default
title: "可选的 Phobos 弹头动画增强"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 弹头动画增强

本功能在每个构建中都会运行。当 Phobos 参与对局时——`[General] Phobos=yes`，
或游戏数据包含这些键——会读取弹头动画键。原版对局，或 `[General] Phobos=no`，
仍保持原来的单动画选择和放置。

在 `rulesmd.ini` 中：

```ini
[General]
CreateAnimsOnZeroDamage=false      ; 布尔值，WarheadType 未设置时的默认值
Conventional.IgnoreUnits=false     ; 布尔值，WarheadType 未设置时的默认值

[AudioVisual]
WarheadAnimZAdjust=-15             ; 整数，WarheadType AnimZAdjust 的默认值

[Warhead]                          ; WarheadType
AnimList.PickRandom=false          ; 布尔值
AnimList.CreateAll=false           ; 布尔值
AnimList.CreationInterval=0        ; 整数，大于 0 才启用计数门
AnimList.ScatterMin=               ; 浮点值，单位 cell；缺省保留 -1 lepton 哨兵
AnimList.ScatterMax=               ; 浮点值，单位 cell；默认值同上
SplashList=                        ; 动画列表；缺省时继承 [CombatDamage] SplashList
SplashList.PickRandom=false        ; 布尔值
SplashList.CreateAll=false         ; 布尔值
SplashList.CreationInterval=0      ; 整数，大于 0 才启用计数门
SplashList.ScatterMin=             ; 浮点值，单位 cell；缺省保留 -1 lepton 哨兵
SplashList.ScatterMax=             ; 浮点值，单位 cell；默认值同上
CreateAnimsOnZeroDamage=           ; 布尔值；缺省时回退到 [General]
Conventional.IgnoreUnits=          ; 布尔值；缺省时回退到 [General]
PlayAnimAboveSurface=false         ; 布尔值
PlayAnimUnderground=true           ; 布尔值
AnimZAdjust=                       ; 整数；缺省时回退到 [AudioVisual] WarheadAnimZAdjust
```

`ScatterMin` 或 `ScatterMax` 缺省时保留 Phobos 的 `-1` lepton 哨兵。只要另一边界
已设置，原生随机范围就包含这个哨兵，不会把缺省边界替换成 `0`。

这些键在 WarheadType 主体末尾读取。`SplashList=` 遵循 Phobos 的可空向量语义：
缺省或 `<default>` 继承全局 `[CombatDamage] SplashList`；显式赋值会整体替换。
规则加载时，名称会按最终分层后的 `[Animations]` 注册表做大小写不敏感匹配，
改写为注册表中的拼写，并丢弃未知名称或空白名称；解析不到任何已注册动画的
显式值会保持为一个“存在但为空”的列表，不会回退。这样未注册的拼写也不会进入
多人规则摘要。全局 `[CombatDamage] SplashList` 使用同一套加载命名。

`select_with_context` 负责选择：

- `CreateAnimsOnZeroDamage` 允许 0 伤害的爆炸继续进入动画选择；没有它时，
  0 伤害不返回动画。
- 水面格子、`Conventional=yes` 的弹头，且不是桥梁结构格时，使用水面列表。
  `SplashList.PickRandom` 随机取一项；否则按伤害值分段选择，与原版全局列表
  的做法一致。`Conventional.IgnoreUnits` 让水面格地面层中的第一个海军单位不再
  被当作陆地，因此命中舰船时使用水面列表，而不是陆地的 `AnimList`。
- `AnimList.PickRandom` 随机取一项，而不是按伤害值分段。它不会像
  `EMEffect=yes` 那样阻止 `Inviso=yes` 的抛射体锁定移动目标。
- `CreateAll` 把对应列表展开为全部条目，并忽略已选中的条目；展开后为空列表时
  不创建任何动画。

`bullet_effects` 负责构造。它在 `PlayAnimAboveSurface=yes` 时把动画抬到格子
地面，在 `PlayAnimUnderground=no` 时丢弃落到地面以下的动画，应用 `AnimZAdjust`
（缺省回退到 `[AudioVisual] WarheadAnimZAdjust`；显式写 `AnimZAdjust=0` 不算
未设置，它会用 0 覆盖全局值，使用动画自身的 art `ZAdjust`），然后按 Phobos 的顺序逐项处理：
先按 `ScatterMin..ScatterMax` 个 cell 散点，再构造动画（构造器会为
`RandomRate=`、弹跳与流星等抽取消耗 Scenario RNG），最后才选择归属方
（`SetAnimOwnerHouseKind`，包括随机归属方的抽取）。`CreateAll` 的每一项都重复
这个“散点 → 构造 → 归属方”顺序，使 Scenario RNG 序列与 Phobos 一致。两个边界都
缺省时，`Inviso` 抛射体散 32 lepton（0.125 cell），其他动画不散点。
`CreationInterval` 在列表展开之前对整个尾部做门控：正数间隔时，如果爆炸有存活
的发射单位，就使用该单位的一个计数器，由它发射的所有带间隔弹头共享；否则使用
按弹头类型共享的计数器。计数器非正时重置为间隔并创建；否则递减并跳过这次
爆炸。间隔为 0 或负数时总是创建。这些计数器——按发射单位共享的计数器，以及
没有存活发射单位时按弹头类型共享的计数器——会随对象和世界进入存档，并在读档后
继续生效；不含这些字段的旧存档从零开始，因此其首次间隔爆炸会创建动画。

`CreateAll`、`Scatter*` 和 `CreationInterval` 只作用于 Bullet 爆炸尾部，也包括
`RadSiteWarhead.Detonate.Full`（Phobos 的 `WarheadTypeExt::DetonateAt` 会走到
`BulletExt::Detonate`）。其他爆炸路径（炸弹、木箱、超级武器和脚本爆炸）仍然
只创建单个动画。

## 残余差异

开关只覆盖上述键；关闭时保留原版选择、原版全局 `[CombatDamage] SplashList`
和原版 `Inviso` 散点。`SplashList` 为空且 `SplashList.PickRandom=yes` 时仍会
消耗一次原生 `RandomRanged(0, -1)` 抽取，与 Phobos 一致。本功能不加载 Phobos
DLL，也不代表完整的 mod 兼容性。
