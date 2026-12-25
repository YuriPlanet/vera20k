---
layout: default
title: "对友军施加狂暴"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 对友军施加狂暴

本功能在每个构建中都会运行。当 Phobos 参与对局时读取该键（`[General] Phobos=yes`、
选项设置，或游戏数据中的 Phobos 键）。原版对局仍保持友军对 `Psychedelic=yes` 免疫。

在 `rulesmd.ini` 中：

```ini
[CombatDamage]
AllowBerzerkOnAllies=false         ; 布尔值
```

设置 `AllowBerzerkOnAllies=yes` 后，`Psychedelic=yes` 的弹头可以让友军单位狂暴，
而不会因为弹头所属方与目标所属方结盟而被拒绝。建筑仍对这种心灵效果免疫，对心灵
效果免疫的目标也仍会被拒绝。

弹头自身的瞄准标志仍然生效：`AffectsAllies=no` 继续拒绝友军目标，因此这个开关只对
本来就允许命中友军的弹头开放友军狂暴。当 Phobos 与 Ares 同时启用时，Ares 的
阵营目标检查（`CanTargetHouse`，含 `AffectsOwner`、`AffectsAllies`、`AffectsEnemies`）
仍会先执行；Phobos 只移除 Ares 后面那道 Psychedelic 友军检查，再由 Phobos 自己的
友军/狂暴门控决定是否放行。

该开关只影响 `Psychedelic=yes` 的狂暴判定：不会让其他心控弹头作用于友军；心灵免疫
和建筑免疫仍会拒绝目标。Phobos 与 Ares 同时启用时，Ares 自己的 `AffectsOwner=no`
仍会在狂暴门控之前拒绝同属方目标。

该键是布尔值，默认 `false`。Phobos 关闭或保持默认值时，原版的友军拒绝仍然存在。
该值与默认值不同时会进入多人规则摘要。