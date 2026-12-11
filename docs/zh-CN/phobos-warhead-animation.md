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
缺省或 `<default>` 继承全局 `[CombatDamage] SplashList`；显式赋值会整体替换，
而解析不到任何已注册动画的值（`none` 或未知名称）会保持为一个“存在但为空”的
列表，不会回退。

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
（缺省回退到 `[AudioVisual] WarheadAnimZAdjust`），按 `ScatterMin..ScatterMax`
个 cell 为每个构造出的动画独立散点，并设置动画的归属方。两个边界都缺省时，
`Inviso` 抛射体散 32 lepton（0.125 cell），其他动画不散点。`CreationInterval`
在列表展开之前对整个尾部做门控：正数间隔时，如果爆炸有存活的发射单位，就使用
该单位的一个计数器，由它发射的所有带间隔弹头共享；否则使用按弹头类型共享的
计数器。计数器非正时重置为间隔并创建；否则递减并跳过这次爆炸。间隔为 0 或
负数时总是创建。

`CreateAll`、`Scatter*` 和 `CreationInterval` 只作用于 Bullet 爆炸尾部。其他
爆炸路径（炸弹、木箱、超级武器和脚本爆炸）仍然只创建单个动画。

## 残余差异

开关只覆盖上述键；关闭时保留原版选择、原版全局 `[CombatDamage] SplashList`
和原版 `Inviso` 散点。`SplashList` 为空且 `SplashList.PickRandom=yes` 时仍会
消耗一次原生 `RandomRanged(0, -1)` 抽取，与 Phobos 一致。`CreationInterval`
计数器不进入存档，和按弹头类型共享的运行时计数器一样，读档后门控重新开始。
本功能不加载 Phobos DLL，也不代表完整的 mod 兼容性。
