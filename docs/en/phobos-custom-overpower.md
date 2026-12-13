---
layout: default
title: "Customize overpower logic"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Customize overpower logic

Stock gamemd hard-codes the charge thresholds of an `Overpowerable=` building:
two retained Tesla chargers bypass a missing-power gate, three switch the
building to its secondary weapon, and one charger is enough for the secondary
weapon while the house has full power. Phobos replaces those counts with
charge layers and lets a BuildingType set both thresholds.

```ini
[BuildingType]                 ; rulesmd.ini, or the map's type data
Overpower.KeepOnline=2         ; layers that keep it online without power
Overpower.ChargeWeapon=1       ; layers that switch to the secondary weapon

[Warhead]                      ; the secondary weapon's warhead
ElectricAssaultLevel=1         ; layers this warhead adds
```

| Key | Default | Effect |
| --- | --- | --- |
| `[BuildingType] Overpower.KeepOnline` | 2 | Charge layers that bypass the missing-power gate; negative never bypasses |
| `[BuildingType] Overpower.ChargeWeapon` | 1 | Charge layers that switch to the secondary weapon; negative never switches |
| `[Warhead] ElectricAssaultLevel` | 1 | Layers added by each retained charger's current secondary warhead |

A charger adds the `ElectricAssaultLevel` of the warhead on its current
secondary weapon (`GetWeapon(1)`), not one per infantry. The building switches
when the sum reaches `Overpower.KeepOnline + Overpower.ChargeWeapon`, or when
the house has full power, the building is online and the sum reaches
`Overpower.ChargeWeapon` alone. `Overpower.ChargeWeapon < 0` suppresses the
switch entirely; `Overpower.KeepOnline < 0` makes the building fail the
missing-power gate whatever its chargers. Ares' `Battery.KeepOnline` still
takes precedence, so a battery-backed type bypasses the gate as before.

The AI pass removes a retained charger whose secondary weapon is missing, has
no warhead, or has `ElectricAssault=no`; the power-gate pass, like Phobos'
hook at `0x4555E4`/`0x45563B`, reads any present secondary warhead's level.
VERA's `BuildingCharge::charge_levels` owns the first sum and
`operational_charge_levels` the second; `tesla_charging::sample_tesla_charge`
and `power_system::is_operational_for_output` consume them. The AI latch hook
is `BuildingClass_AI_UpdateOverpower` at `0x4400F9`; the operational gate
reads the same list through the building's own update.

`[General] Phobos=no` keeps the stock counts and ignores the keys. The keys
themselves turn the Phobos switch on when no `Phobos=` key answers, and a
retail game without them behaves exactly like gamemd.
