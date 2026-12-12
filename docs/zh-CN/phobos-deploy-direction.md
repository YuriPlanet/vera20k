---
layout: default
title: "Phobos 载具部署方向与动画"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 载具部署方向与动画

这些语句让载具选择部署朝向、按方向播放部署动画，并在动画期间保持本体可见：

```ini
[AudioVisual]
DeployDir=2                        ; 全局默认朝向，0-7，1/8 圈

[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
DeployDir=1                        ; 0-7，-1 表示取消朝向限制
DeployingAnim.KeepUnitVisible=no   ; 默认 no
DeployingAnim.ReverseForUndeploy=yes ; 默认 yes
DeployingAnim.UseUnitDrawer=yes    ; 默认 yes
DeployingAnims=DEPL1,DEPL2,DEPL3   ; 覆盖 DeployingAnim=
IsSimpleDeployer.ConsiderPathfinding=no
IsSimpleDeployer.DisallowedLandTypes=water,beach
```

`DeployDir=` 是简单部署载具部署前转向的 1/8 圈朝向；填 `-1` 取消限制。有
`DeployingAnim=` 或 `DeployingAnims=` 的载具在不写该键时继承
`[AudioVisual] DeployDir=`；没有部署动画的载具默认不限制，但显式写了
`DeployDir=` 时仍会先转向再部署。
`DeployingAnim.AllowAnyDirection=yes` 只取消由部署动画继承来的方向限制，
显式 `DeployDir=` 仍然生效；仅对地面单位有效。

`DeployingAnims=` 覆盖单个 `DeployingAnim=`。方向槽数取不大于列表长度的最大 2 的幂
（20 个用 16 向，40 个用 32 向）；少于 8 个时只播放第一个动画。

`DeployingAnim.KeepUnitVisible=yes` 在部署动画播放期间保持单位本体可见。
`DeployingAnim.ReverseForUndeploy=no` 反部署时正放动画。
`DeployingAnim.UseUnitDrawer=no` 使用动画自己的色盘，而不是单位色盘与所属色。

`IsSimpleDeployer.ConsiderPathfinding=yes` 还会在部署前执行单位的
`IsClearToMove` 地块通路判定；不可通行的地块会显示禁止部署的光标。

`IsSimpleDeployer.DisallowedLandTypes=` 禁止在列出的地块类型上部署；不写时，
`DeployToLand=` 的着陆单位默认 `water,beach`，其他载具默认 `none`。

## 来源

Phobos `UnitTypeExt`（`DeployDir`、`DeployingAnims`、`DeployingAnim.*`、
`IsSimpleDeployer.*`）及 `UnitClass_SimpleDeployer_Deploy` /
`UnitClass_SimpleDeployer_Undeploy` 钩子（`0x739AC0`、`0x739CD0`）；
`UnitClass_Draw_It_KeepUnitVisible`（`0x73CF46`）。

## VERA20K 的归属

规则读取在 `src/rules/native_processing/pass_techno.rs`，投影到
`ObjectType`。部署朝向、动画选择与倒放位于
`src/sim/unit_simple_deploy.rs`。部署地块检查在 `src/sim/deploy.rs`。
本体可见性在 `src/app/presentation/instances/shp.rs`，色盘开关在
`src/app/presentation/instances/overlays.rs`。
