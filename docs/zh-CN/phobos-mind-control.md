---
layout: default
title: "心灵控制增强、自定义过载与变形重置"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 心灵控制增强、自定义过载与变形重置

本功能在每个构建中都会运行。当 Phobos 参与对局时读取这些键（`[General] Phobos=yes`、
选项设置，或游戏数据中的 Phobos 键）。原版对局仍保持原有的心控容量、过载表与变形后心控状态。

## 心灵控制范围、体积与心控线

在 `rulesmd.ini` 中：

```ini
[General]
MindControl.IgnoreSize=yes        ; 布尔值，默认 yes
MindControlLink.VisibleToHouse=all ; none|owner|allies|team|enemies|all，默认 all
MultiMindControl.ReleaseVictim=no ; 布尔值，默认 no
Convert.ResetMindControl=no       ; 布尔值，默认 no

[TechnoType]
MindControlRangeLimit=1.5         ; 浮点格数，默认 0；大于 0 才启用
MindControl.IgnoreSize=            ; 可空布尔值；缺省继承 [General]
MindControlSize=1                 ; 整数，默认 1
MindControlLink.VisibleToHouse=    ; 可空枚举；缺省继承 [General]
MultiMindControl.ReleaseVictim=    ; 可空布尔值；缺省继承 [General]
Convert.ResetMindControl=          ; 可空布尔值；缺省继承 [General]

[Warhead]                          ; WarheadType
MindControl.Anim=                  ; 可空动画名；缺省回退到 [CombatDamage] ControlledAnimationType
```

- `MindControlRangeLimit=` 大于 0 时，被心控单位在每帧早期更新中检查与控制器之间的距离
  （`ObjectClass::Distance_To`，不含高度）。距离超过该值即被释放。非正值关闭此检查。
- `MindControl.IgnoreSize=no` 时，心控容量按目标的 `MindControlSize=` 之和计算，而不是按
  被控节点个数。容量已满但仍满足释放规则时，新捕获会按名单顺序释放旧被控单位，
  直到新目标的体积能放下。
- `MultiMindControl.ReleaseVictim=yes` 允许有限容量控制器在过载前释放最早的被控单位；
  `no` 时容量不足会拒绝新的捕获。
- Phobos 开启时释放被控单位会交还原所属方；若原所属方已被击败，则改交给
  `Neutral`（中立）所属方。
- `MindControlLink.VisibleToHouse=` 决定哪些所属方能看到该控制器的心控连线：`none` 不可见，
  `owner`/`self` 仅控制者，`allies`/`ally` 含盟友，`team` 含队友，`enemies`/`enemy` 含敌人，
  `all` 全部可见。
- 弹头 `MindControl.Anim=` 覆盖命中时加在心控目标上的动画名。缺省或 `<default>` 使用
  `[CombatDamage] ControlledAnimationType`。

## 自定义心控过载

```ini
[CombatDamage]
Overload.ParticleSysCount=5       ; 整数，全局默认 5

[TechnoType]
Overload.Count=3,6,10,50          ; 可空整数列表；<default> 清空并继承全局
Overload.Damage=0,50,100,500      ; 可空整数列表；缺省继承 [CombatDamage] OverloadDamage
Overload.Frames=30,60,60,60       ; 可空整数列表；缺省继承 [CombatDamage] OverloadFrames
Overload.DeathSound=              ; 可空音效；none/<none> 静音，缺省继承 [AudioVisual] MasterMindOverloadDeathSound
Overload.ParticleSys=             ; 可空粒子系统；缺省继承 [CombatDamage] DefaultSparkSystem
Overload.ParticleSysCount=        ; 可空整数；缺省继承 [CombatDamage] Overload.ParticleSysCount
```

- `Overload.Count`、`Overload.Damage`、`Overload.Frames` 按索引一一对应，分别给出每一级
  过载所需的心控数量、每跳伤害和伤害间隔帧数。整个值写为 `<default>` 时清空该类型的覆盖，
  改用全局表；无效项会被跳过。
- `Overload.DeathSound=` 在到期的过载结算行伤害大于 0 时首次播放；结算到伤害不大于 0 的行
  会重置该标记，使后续再加害的行可以再次播放。显式设置 `none` 或 `<none>` 表示静音，
  不能再回退到全局音效。
- `Overload.ParticleSys=` 选择过载时的粒子系统；`Overload.ParticleSysCount=` 控制生成数量。
  每个粒子系统按原版火花顺序抽取两次方向随机数。未知粒子系统名会回退到默认火花系统。
- 过载计时、伤害间隔和“本段过载音效已播放”标记仍随控制管理器进入存档。

## 变形后重置心控

`Convert.ResetMindControl=`（`[General]` 默认 `false`，按类型可覆盖）在单位完成变形后
读取**变形前类型**的设置：

- 变形完成后，会按单位当前老兵等级统计变形后类型所有武器中 `MindControl=yes` 弹头的最大
  `Damage=`，以及是否存在 `InfiniteMindControl=yes`；这一步和下面的“无控制器时新建”
  都不受该键控制。
- 变形后类型有正心控容量（存在 `MindControl=yes` 且 `Damage > 0` 的武器）但没有控制器时，
  会安装新的控制器。
- 已有控制器时，由变形前类型的 `Convert.ResetMindControl=` 决定是否重置：关闭时原有控制器
  原样保留；开启时，变形后类型没有正心控容量则释放全部被控单位并移除控制器，否则在非无限
  心控且变形后类型的有效控制数（`IgnoreSize=no` 时为被控单位心控体积之和）超过新上限时，
  从下标达到新上限的节点开始由新到旧释放，并更新控制上限与无限标记；无限心控不释放
  现有被控单位，只更新这些值。

## 残余差异

- `MindControl.Anim=` 与 `Overload.ParticleSys=` 按已加载的动画/粒子系统类型名解析；找不到
  名称时分别回退到全局心控动画和默认火花系统；后一层中的未知名称会覆盖前一层已有效的
  名称，而不是保留前一层。
- `MindControlRangeLimit=` 使用原版二维地距，与 Phobos 的距离实现一致，不额外计入高度差。