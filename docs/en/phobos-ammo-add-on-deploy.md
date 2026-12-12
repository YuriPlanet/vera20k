---
layout: default
title: "Ammo on a simple deployer's deploy and undeploy"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ammo on a simple deployer's deploy and undeploy

Every VERA20K build contains this Phobos feature. A game's rules, mode or map turns the Phobos switch on with this key or with `[General] Phobos=yes`; with stock data the switch stays off and a simple deployer's ammo does not change.

Stock `IsSimpleDeployer=yes` units keep their ammo across deploy and undeploy. A VehicleType can author a signed change that both completed transitions apply. The result stays between zero and the type's maximum; a deploy that also converts through Ares `Convert.Deploy` uses the converted type's `Ammo=` as its cap.

```ini
[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
Ammo=5                     ; maximum rounds
Ammo.AddOnDeploy=2         ; integer, default 0
```

- `[VehicleType] Ammo.AddOnDeploy=` (integer, default 0): the signed rounds added when a deploy or undeploy completes. The same value is added on both transitions, as Phobos' undeploy hook calls the same helper without inverting it. A value of 0 means no change.
- The count is clamped to `0..=Ammo=`, using signed arithmetic; the reader parses the key as a signed 32-bit integer. A positive value can refill a unit on undeploy as well as on deploy.
- Only a VehicleType reads the key. Phobos stores it in `UnitTypeExt`; an Infantry, Aircraft or Building type with the same key is ignored, and the ignored key does not turn the Phobos switch on.
- With `[General] Phobos=no`, or the Options switch **Off**, the key is retained in the type but has no effect. `yes`, or a key on a VehicleType, opens the switch.
- A completed deploy or undeploy whose count actually changes starts the native `StartReloading` clock (`0x006FB080`). A clamped no-op does not. The ammunition pips read the live count, so no separate redraw mark is needed.
- Ares `Convert.Deploy` supplies the cap only for a deploy, and only while Ares can perform the conversion. The converted type's `Ammo=` is used only when it is non-negative; a negative value falls back to the current type for this clamp, matching Phobos' `maxAmmoOverride >= 0` check. The change is applied before the conversion, so a conversion that then fails still keeps the authored change, as Phobos does. The conversion's own capacity transfer still runs afterwards; a converted type with `Ammo=-1` therefore ends at the native unlimited-ammo count. VERA20K does not model Phobos' `Mark(MarkType::Change)` because its drawing reads the ammo owner directly.
- An `Ammo=-1` **current** type is the original unlimited-ammo representation. Phobos' `std::clamp(0, -1)` has an undefined range; VERA20K settles it as a cap of 0, so the count lands on 0 rather than wrapping. This is a documented residual, not a stock-data path.

## Native locations

- Key and default: Phobos `src/Ext/UnitType/Body.cpp` reads `Ammo.AddOnDeploy` into `UnitTypeExt::Ammo_AddOnDeploy`; `src/Ext/UnitType/Body.h` gives it a default of 0.
- Change: Phobos `UnitExt::HandleOnDeployAmmoChange` (`src/Ext/Unit/Body.cpp`) returns for 0, takes the optional converted type's `Ammo=` or the current type's `Ammo=`, computes `original + add`, clamps to `0..=maxAmmo`, and calls `StartReloading()` and `Mark(MarkType::Change)` only when the count changed.
- Deploy: `DEFINE_HOOK(0x739AC0, UnitClass_SimpleDeployer_Deploy, 0x6)` in `src/Ext/Unit/Hooks.SimpleDeployer.cpp` (return `0x739CC3`). After `UnitClass::Deployed` becomes true it resolves the Ares `Convert.Deploy` type's `Ammo=` and calls the change helper, then plays `DeploySound`.
- Undeploy: `DEFINE_HOOK(0x739CD0, UnitClass_SimpleDeployer_Undeploy, 0x6)` (return `0x739EBD`). After `Deployed` becomes false it calls the same helper with the current type's `Ammo=` as the cap, then plays `UndeploySound`.
- VERA20K applies the change after the completed transition's `Deployed` write and before the deploy/undeploy sound, so a conversion that follows sees the changed count.
- Sources: `src/Ext/UnitType/Body.cpp`, `src/Ext/UnitType/Body.h`, `src/Ext/Unit/Body.cpp` and `src/Ext/Unit/Hooks.SimpleDeployer.cpp`.

## VERA20K ownership

- `rules/object_type.rs`: `ObjectType::ammo_add_on_deploy`, the constructor default 0.
- `rules/object_type/reader.rs`: the Vehicle-only `phobos_read` of `Ammo.AddOnDeploy`.
- `rules/ruleset/country_side.rs`: `ammo_add_on_deploy_for` requires both `phobos()` and a Vehicle type.
- `sim/ammo.rs`: `TechnoAmmo::change_for_deploy` adds with saturation and clamps to `0..=maximum`, leaving `max` for the later Ares `change_type_capacity`.
- `sim/unit_simple_deploy.rs`: `update_unit_simple_deploy` records a completed transition; `apply_deploy_ammo_change` resolves the cap, applies the delta and starts `StartReloading` on a real change.
- `rules/ruleset/config_hash.rs`: `phobos-ammo-add-on-deploy-v1`, only while Phobos is on and at least one VehicleType authors a non-zero value.
