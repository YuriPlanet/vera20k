---
layout: default
title: "允许 AI 攻击友军"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 允许 AI 攻击友军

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
