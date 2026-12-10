---
layout: default
title: "建筑的初始朝向"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 建筑的初始朝向

所有构建都包含此 Phobos 功能，并通过 Phobos 开关启用：建筑可以朝任意方向出现，而不必朝北；每个类型也可以选自己的方向或随机方向。

```ini
[General]                         ; rulesmd.ini
BuildingStartFacing=0             ; 整数，256 等分圆，默认 0（正北）
BuildingStartFacing.Random=false  ; 布尔，默认否

[GAPOWR]                          ; [BuildingTypes] 里的一项
StartFacing=                      ; 整数，默认取 [General]
StartFacing.Random=               ; 布尔，默认取 [General]
```

方向按 256 等分圆取值（`0..255`），与泰伯利亚之日的 8 等分 `StartFacing` 不同，并按 Phobos 的 `static_cast<BYTE>` 截断为一个字节。按类型的键是 Phobos 的 `Nullable`：`StartFacing=32` 覆盖全局值，空值、`none` 或无效值则继承全局；`StartFacing.Random=no` 为该类型关掉全局的随机朝向。

四个键在所有构建中都会读取。只要出现该键，本局就会打开 Phobos 开关（`rules::phobos_switch`）；`[General] Phobos=no` 会让整个功能保持关闭，即使各段仍写着这些键；原版规则仍让每座建筑朝北。

随机朝向时，每座建筑从场景随机序列里取一次 `RandomRanged(0, 255)`；构造函数保留取到的值，因此放置被拒绝后重试不会再抽一次。

## 原生位置

- `BuildingClass::Mission_Construction` 在 `0x00449AFE` 从休眠的 `BuildingType+0xED8` 字节写入躯干朝向（`mov ch,[eax+0xED8]`），原版数据把它保持在 0。Phobos 的 `BuildingClass_Mission_Construction_StartFacing` 用规则给定的方向替换该字节，并从 `0x00449B04` 继续。
- `Mission_Selling` 在 `0x00449DAA` 为比较读取同一字节（`mov ebx,[eax+0xED8]`），并在 `0x00449DE9` 写入它（`mov ch,[eax+0xED8]`）。Phobos 的 `BuildingClass_Mission_Selling_StartFacing_Compare` 与 `..._Set` 分别替换这两处，并从 `0x00449DB0`、`0x00449DEF` 继续。
- `TechnoClass::Unlimbo` 取调用方的 `DirType`（`0x006F6D9A mov ah,[esp+0x30]`，在 `0x006F6DA5` 存入），并在 `0x006F6DAA`（`FacingClass::Snap`，`0x004C9300`）把躯干转向它。Phobos 的 `TechnoClass_Unlimbo_BuildingStartFacing`（`0x006F6D9E`，替换 `push ecx` 与 `lea ecx,[esi+0x388]`）把 AH 换成规则给定的方向，并跳过 `AbstractFlags::Foot`、`LaserFence` 类型以及场景从地图文件创建的建筑。

来源：`src/Ext/Building/Hooks.cpp`、`src/Ext/Building/Body.h`、`src/Ext/BuildingType/Body.cpp` 与 `src/Ext/Rules/Body.cpp`（作者 Noble Fish）。

## VERA20K 的归属

- `rules/ruleset/general.rs`：`[General] BuildingStartFacing` 与 `BuildingStartFacing.Random`，经 `phobos_switch::phobos_read` 读取。
- `rules/object_type.rs` 与 `rules/object_type/reader.rs`：按建筑类型的 `StartFacing` 与 `StartFacing.Random`，作为可空覆盖；非建筑类型从不读取它们。
- `sim/world/world_spawn/construction.rs`：`structure_start_facing` 在实体构造时决定一次方向，并保留在躯干朝向里，对应 Phobos 的 `ConstructionStartFacing`。
- `sim/world/world_spawn/constructed_reveal.rs`：`ruled_structure_facing` 让该方向穿过 Unlimbo，而不取放置调用方的方向；地图自带的建筑保留地图给的方向，激光栅栏被排除。
- `sim/world/techno_ai/building_missions.rs`：建造任务的就绪步骤在 `0x00449AFE` 的移植点上写回同一方向，而不是该类型休眠的北方。
- `rules/ruleset/config_hash.rs`：Phobos 开启时，全局值与按类型值进入多人规则摘要。

VERA20K 在构造时定下方向，而不是等第一次 Unlimbo 尝试，因此放置前取消的工厂产品会消耗一次 Phobos 不会消耗的场景抽样。建造任务的就绪步骤会重写构造时保留的值，所以建筑建成后仍朝规则给定的方向；VERA20K 的出售不写躯干朝向，Phobos 的两个出售 hook 无从替换。
