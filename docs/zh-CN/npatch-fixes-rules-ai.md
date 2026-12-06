---
layout: default
title: "NPatch 规则与 AI 修复"
lang: zh-CN
---

# NPatch 规则与 AI 修复

属于 NPExt 缺陷修复链的一部分；见 [NPatch 功能与 NPExt 修复](npatch-features.md)。

## 规则与重复 INI 读取

- #2928（NPExt 条目 5）：缺少 `PrismSupportModifier=` 的 `[General]` 趟次会原样保留已存百分比，而不是再乘一次 100（`ReadGeneral67114F`，缩放位于 `0x0067116E`）。Ares 构建保留 Ares 自己的重缩放（`RulesClass_Addition_General_PrismSupportModifier`，`0x1005D040`），它会让大多数值在每次无键趟次后少一。
- #2929（NPExt 条目 88）：既不写 `Pip=` 也不写 `OccupyPip=` 的 Rules 趟次会保留已存帧。`ReadPip`（`0x004748A0`）从相邻名称数组中该已存帧的槽位推导 `ReadString32` 默认值（`0x0081B9B0`），于是帧 3 每趟都重读「red」，11/12 重读 Ammo/Tiberium，导致 pip 漂移。Process 所有者在第一趟之前从层栈决定该开关（`NPatchInputs::fixes_from_layers`，也就是投影后 `RuleSet::npatch_fixes` 读的同一个所有者），并交给类型处理器；已存名称仍会扫描，未知名称仍返回 1。第一趟不变。

## 超武与 AI 策略

- #2933（NPExt 条目 86）：秘密实验室的启动分配在剩余选项中均匀抽取，移除已授予项，并为后续实验室重新填满整个列表。原生 `AssignSecretLabProduction68C050`（`68C112..68C1B5`）用抽到的位置去对照原始数组——范围收缩、重复授予——并在实验室数量超过类型时提前返回，让所有实验室空转。NPExt 的确切改写未被反汇编；这里实现的是报告所述的修正后契约。实验室不超过类型数时抽取范围与原生一致；每重新填满一个实验室就多一次抽取。
- #2935（NPExt 条目 9）：AI 超武集结点挑选（`AI_FindBestRallyTarget50CBF0`，选择 `0x0050CF38..0x0050D16B`）会跳过完全隐形的条目，而不是让它的 `RandomRanged(0, best + 10)` 抽取压过所有真实候选。
- #2936（NPExt 条目 11）：预先选定的 ChronoWarp 点击在其配对 Sphere 被持有时会被拒绝，且不写入（IsSuspended，由 `Update_Owned_Supers @ 0x0050AF10` 在低电量或无在线提供者时对 IsPowered Sphere 设置）。原生 `Fire_SW @ 0x004FAE50` 通过 ClickFire 的 PostClick 豁免（`0x006CB933..0x006CB95F`）发射该传送，然后在被持有时清除 Sphere 的就绪并重启其倒计时（`0x004FAEA6..0x004FAEC1`）。
- #2938（NPExt 条目 80）：心灵控制塔打击的区域伤害把击杀记在控制塔所有者名下。原生传的是雷暴的房屋槽位（`0x00A9FACC`）——没有活动风暴时为空——因此建筑击杀既不得分，也不计入摧毁建筑数。
