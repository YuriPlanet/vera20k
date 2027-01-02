---
layout: default
title: "Nonprovocative 弹头"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Nonprovocative 弹头

本功能在每个构建中都会运行。当 Phobos 参与对局时读取该键（`[General] Phobos=yes`、
选项设置，或游戏数据中的 Phobos 键）。原版对局仍保留原有的警报和响应。

在 `rulesmd.ini` 中：

```ini
[Warhead]                          ; WarheadType
Nonprovocative=false               ; 布尔值
```

设置 `Nonprovocative=yes` 后，这种弹头的命中不再引发响应：

- 对基地建筑的伤害不会触发 `RespondToBaseAttack`，因此 AI 玩家不会因为基地建筑
  或 `ToProtect=true` 的单位被攻击而派出防御响应。
- 被命中的建筑不会发送“受到攻击”的雷达提示/EVA 播报，也不会附加攻击者标记；
  它普通的受击反应仍会运行。
- 被命中的受保护单位不会发送 EVA 警报；矿车被攻击时不会播放警报音效或 EVA
  事件；不会产生队伍报告或 `Whiner=true` 队伍的报告。
- 原生报复判定返回 false，因此被命中的单位不会自动报复。
- 存活的目标不会触发 `attacked` 触发器事件（6/44；启用 Ares 时还包括 Ares 的
  84/83 攻击触发器事件）；Kill、Destroy 与检查实际伤害的触发器仍照常运行。

伤害本身不变：掉血、死亡以及检查实际伤害的触发器仍照常运行。弹头只抑制警报、
AI 防御响应、报告、attacked 触发器事件和自动报复。手动指令和脚本攻击仍然有效。

## 说明

Ares 的 EMP 警告有意不抑制（Phobos 也不抑制）。VERA20K 没有需要抑制的
CombatAlert 路径。`ShieldClass::ResponseAttack` 路径同样会被抑制：`Nonprovocative=yes`
弹头的护盾吸收包不会发出建筑受袭或矿车受袭响应。