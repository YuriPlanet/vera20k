---
layout: default
title: "可选的 Phobos 自定义空降任务"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 自定义空降任务

这个 Phobos 功能包含在每种构建中。它在 `SpawnParachuted` 放置空降步兵或载具后选择其初始任务：受人类玩家控制的房子默认警戒（Guard），AI 房子默认巡猎（Hunt），规则可以改写。原版游戏或 `[General] Phobos=no` 保持原有分工：`InfantryClass::SpawnParachuted` 自己排队 Guard/Hunt；载具的 `ObjectClass::Paradrop` 只负责放置，保留当前任务（通常是 Guard）。

在 `rulesmd.ini` 中：

```ini
[General]
ParadropMission=Guard             ; Mission，人类玩家
AIParadropMission=Hunt            ; Mission，AI

[MTNK]                            ; 任意 TechnoType
ParadropMission=                  ; Mission 或 none；缺省继承 [General]
AIParadropMission=               ; Mission 或 none；缺省继承 [General]
```

两个全局键都是 Phobos 输入：任意一个都会为本局打开 Phobos，效果同 `[General] Phobos=yes`；单位类型上的键也一样。任务名使用与地图任务名相同的 32 项表，因此 `Area Guard`、`Wait`、`Paradrop Approach` 等带空格的名字也能不区分大小写地识别。全局键是 `Valueable<Mission>`：缺省、空值或未知名称保留 Guard/Hunt。类型字段是 `Nullable<Mission>`：`<default>`、`none` 或 `<none>` 会清除覆盖并继承全局值；未知名称保留此前的值。

Phobos 的 `FootClass_Paradrop` 钩子替换步兵和载具的 `SpawnParachuted` 槽位（`0x7EB140`、`0x7F5D58`）。基础 `ObjectClass::SpawnParachuted` 成功后，它读取 `Owner->IsControlledByHuman()`，对步兵或载具排队该类型的任务，没有类型值就用全局值；只有步兵随后播放空降动作。VERA 在 `RuleSet::phobos()` 为真时从 `spawn_parachuted` 走同一分支；Phobos 关闭时，上面的原版步兵和载具路径不变。Ares 的非步兵投放路径也进入这个函数，因此 `AircraftClass_Paradrop_Units` 投下的载具同样使用配置的任务。

排队的任务会改变对局决策，所以全局值和每个写入的单位类型覆盖都会以 `phobos-paradrop-mission-v1` 进入 `RuleSet::simulation_config_hash`；默认值不添加标签。

## 残余

钩子还会设置 `TechnoExt::OnParachuted`；这个临时标志属于单独的坠落伤害功能，本功能不改变它。由于这里没有设置该标志，等 Phobos 的坠落伤害功能移植后，空降步兵或载具会少了它的坠落伤害豁免；目前 VERA 还没有这个标志的消费者。不在任务表中的名称对全局键会被忽略，对单位类型会保留旧覆盖；只有自定义数据会走到这里。

VERA 通过现有的 `infantry_do_action(DO_PARADROP, force)` 动作入口播放步兵空降动作，而不是逐指令调用 `PlayAnim(Sequence::Paradrop)`。这让动作落在 VERA 的动作模型中，但不是对 Phobos 调用的逐指令移植。

本功能不加载 Phobos DLL，也不构成完整的 mod 兼容性。
