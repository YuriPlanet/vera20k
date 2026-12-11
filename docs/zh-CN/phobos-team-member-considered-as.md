---
layout: default
title: "Phobos 小队成员视为其他类型"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 小队成员视为其他类型

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

`[TechnoType] TeamMember.ConsideredAs=` 列出一组其他 TechnoType，单位在队伍招募成员时可以顶替这些类型。它同时作用于 AI 的队伍招募和“创建作战小队”（`Create Team`）脚本动作。只影响地图上已经存在的单位：这个键不会让 AI 自行想要或生产列表中的类型。

```ini
[SOMETECHNO]
TeamMember.ConsideredAs=OTHER,ANOTHER  ; TechnoType 列表
```

搜索 TaskForce 时按条目顺序进行。条目的类型等于单位自身类型，或出现在单位的列表中时，该条目接受这个单位。一次招募中一个单位只占用一个条目，因此列表中的类型可以先占用靠前的条目，把单位自身类型留给后面的条目。成员离队时也用同一规则找出它占用的条目。列表保持 INI 顺序。

队伍询问还缺哪些成员时，先用地上的现有成员抵扣其自身类型。只有自身类型不再缺人时，才按列表决定：消耗列表中第一个仍然缺少的类型。AI 的生产统计对地图上已有单位也采用同样顺序，先自身类型、再列表；如果某个单位的“视为”类型补上了最后一个需求，就不会再为它留下生产候选。单位仍要满足普通招募检查（归属、任务、未加入队伍、地图与队伍招募标志）；这个键只改变类型判断。

队伍定义安装时，会按照当前生效的 Phobos 开关建立映射（[Phobos 开关](phobos.md#the-phobos-switch)）。Phobos 关闭，或启动设置为 **Off** 时，处理后的规则仍保留列表，但队伍定义不使用它，原版招募继续按精确类型匹配。

来源：Phobos 在 `src/Ext/TechnoType/Body.cpp` 中读取 `TechnoTypeExt::TeamMember_ConsideredAs`（字段声明在 `src/Ext/TechnoType/Body.h`），并在 `src/Ext/Team/Hooks.cpp` 中挂钩四个原生位置：

- `TeamClass_CanAddMember_Consideration @ 0x006EA6BE` — `Can_Add_Member` 找到第一个类型等于单位自身类型、或包含其列表类型的 TaskForce 条目。
- `TeamClass_LiberateMember_Consideration @ 0x006EA8E7` — 离队时用同样的搜索找出成员占用的条目。
- `TeamClass_RecruitMember_Consideration @ 0x006EAD73` — 招募时，当前条目类型等于单位自身类型或出现在其列表中，就接受该单位。
- `TeamClass_GetTaskForceMissingMemberTypes_Consideration @ 0x006EF57F` — 缺失成员扫描先取单位自身类型，再按 INI 顺序遍历列表，移除第一个仍然缺少的类型。

## VERA20K 中的归属

- `rules/object_type.rs` — 每类型的 `team_member_considered_as` 字符串列表，保持 INI 顺序。
- `rules/object_type/reader.rs` — `TeamMember.ConsideredAs` 的 Phobos 读取，使用 `0x800` 字节的 INI 缓冲区，并丢弃空项。
- `sim/teams/definitions.rs` — `member_considered_as` 映射及其 `considered_as`、`accepts`、`entry_slot`、`remove_needed` 操作。
- `sim/teams/registry_install.rs` — 安装队伍定义时从规则建立映射，仅在 `RuleSet::phobos()` 表示 Phobos 生效时执行。
- `sim/teams/saved.rs` — 映射随保存的队伍定义一起写入；没有该字段的存档读为空映射。
- `sim/team_script_vm/mod.rs` — `needed_types` 通过 `remove_needed` 抵扣已有成员。
- `sim/team_script_vm/membership.rs` — `Can_Add` 与招募选择第一个可接受的 TaskForce 条目，Unit/Infantry/Aircraft 的实时路径使用同一类型判断。
- `sim/team_script_vm/parallel_team.rs` — 预索引的招募桶把每个单位同时放入自身类型和每个列表类型下，并去重。
- `sim/team_script_vm/roster.rs` — 离队时通过 `entry_slot` 找出条目。
- `sim/team_script_vm/ai_team_creation.rs` — 战役中没有工厂的队伍，可以通过一个被视为该条目类型的现有单位通过准入。
- `sim/ai_unit_choice.rs` — 生产统计对每个地图单位先自身类型、再按 INI 顺序尝试列表类型，每个单位最多消耗一个需求。

## 残留差异

- 只安装同类别目标。原生招募只遍历 TaskForce 条目所属类别的单位数组，因此 InfantryType 列出 Vehicle（或反过来）不会被 VERA 移植的路径走到；安装时会丢弃这种映射，而不是保留一个没有招募路径能使用的映射。
- `TeamMember.ConsideredAs` 与其他 Phobos 值列表一样，通过 `0x800` 字节的 INI 缓冲区读取；更长的值会在该缓冲区处被截断。
- 在此字段存在之前写出的存档，其保存的队伍定义没有该映射，因此这类存档仍按精确类型匹配。带有该功能的存档会保留写入时的映射。
