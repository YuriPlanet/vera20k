---
layout: default
title: "Phobos deploy direction and animation"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos deploy direction and animation

These keys let a vehicle choose its deployment facing, play directional
deployment animations and keep the unit visible while it plays:

```ini
[AudioVisual]
DeployDir=2                        ; global default facing, 0-7 (1/8 turns)

[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
DeployDir=1                        ; 0-7, or -1 to disable the restriction
DeployingAnim.KeepUnitVisible=no   ; default no
DeployingAnim.ReverseForUndeploy=yes ; default yes
DeployingAnim.UseUnitDrawer=yes    ; default yes
DeployingAnims=DEPL1,DEPL2,DEPL3   ; replaces DeployingAnim=
IsSimpleDeployer.ConsiderPathfinding=no
IsSimpleDeployer.DisallowedLandTypes=water,beach
```

`DeployDir=` is the eighth-turn facing a simple deployer turns to before it
deploys. `-1` turns the restriction off. A vehicle with `DeployingAnim=` or
`DeployingAnims=` inherits `[AudioVisual] DeployDir=` when the type leaves the
key out; a vehicle without a deploying animation has no default restriction,
but an explicit `DeployDir=` still turns it before deployment.
`DeployingAnim.AllowAnyDirection=yes` removes the inherited animation-facing
restriction only; an explicit `DeployDir=` still applies. It applies to ground
units.

`DeployingAnims=` replaces the single `DeployingAnim=`. The number of direction
slots is the largest power of two no greater than the list length (20 entries
use 16, 40 use 32); fewer than eight entries always play the first animation.

`DeployingAnim.KeepUnitVisible=yes` keeps the unit body drawn while the
deployment animation plays. `DeployingAnim.ReverseForUndeploy=no` plays the
animation forward on undeploy. `DeployingAnim.UseUnitDrawer=no` draws the
animation with its own palette instead of the unit's colours.

`IsSimpleDeployer.ConsiderPathfinding=yes` also runs the unit's
`IsClearToMove` cell passability test before deployment, so an impassable cell
shows the forbidden-deploy cursor.

`IsSimpleDeployer.DisallowedLandTypes=` blocks deployment on the listed land
types. When unset, a `DeployToLand=` lander defaults to `water,beach`; other
vehicles default to `none`.

## Source

Phobos `UnitTypeExt` (`DeployDir`, `DeployingAnims`, `DeployingAnim.*`,
`IsSimpleDeployer.*`) and the `UnitClass_SimpleDeployer_Deploy` /
`UnitClass_SimpleDeployer_Undeploy` hooks (`0x739AC0`, `0x739CD0`);
`UnitClass_Draw_It_KeepUnitVisible` (`0x73CF46`).

## Where VERA20K owns it

Rules are in `src/rules/native_processing/pass_techno.rs` and projected onto
`ObjectType`. Deployment facing, animation selection and reverse playback live
in `src/sim/unit_simple_deploy.rs`. The deployment-cell checks are in
`src/sim/deploy.rs`. Body visibility is in
`src/app/presentation/instances/shp.rs`; the palette switch is in
`src/app/presentation/instances/overlays.rs`.
