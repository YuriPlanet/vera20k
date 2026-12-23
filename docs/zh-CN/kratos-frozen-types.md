---
layout: default
title: "冻结类型"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 冻结类型

`[TechnoType]` 上的 `Wreck=yes` 会把该类型标记为无法使用的残骸：它不会移动、不会寻找目标，也不会旋转炮塔。

```ini
[HTNK_HULK]
Wreck=yes
```

在 Kratos 中，该键是每个单位 `Freezing` 字节的三个来源之一（`src/Ext/TechnoType/Status/Freeze.cpp`），另外两个是运行中的 `Freeze` 脚本和 `VectorFreezeActive` 锁存。`Freezing` 随后会在每次更新时清空单位目标并使其停止（`TechnoStatus::OnUpdate_Freeze`），对 `TechnoClass::IsUnderEMP`（`0x70EFD0`）回答 yes，并让引擎的移动与朝向钩子拒绝推进它（`0x4CCBB3`、`0x54AED0`、`0x6622E0`，以及 `0x736A95` 的炮塔旋转分支）。

VERA 在 `rules::kratos_freeze` 中根据类型推导该状态，对 `Wreck` 而言是精确的：残骸只要存在就一直冻结，因此不需要每单位标志或存档字段。每单位来源将来会随各自的 owner 一起加入运行时输入，而不是再加第二个状态。目前有三个 owner 读取它：

- `world::object_turn` — 地面与空中移动器的 Process 在做任何事之前返回，因此对象保持坐标、朝向和待执行路线；
- `world::techno_ai::target_scan` — 对象既不扫描目标也不反击；
- `movement::turret::facing_update` — `TurretSpins` 类型跳过旋转分支，与 `0x736A95` 钩子跳到 `0x736AD5` 完全一致，因此普通待机路径仍会运行。

残差：`TechnoClass::IsUnderEMP` 尚未门控，所以直接询问该谓词的代码（EMP 电花、部署、navcom）仍会把对象视为可操作。上面的移动分支覆盖了原版拒绝推进冻结单位的全部位置，这正是该键的用途。
