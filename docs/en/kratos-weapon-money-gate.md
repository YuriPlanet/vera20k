---
layout: default
title: "Weapon money gate"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Weapon money gate

`NoMoneyNoTalk` on a `[WeaponType]` keeps the shot from starting until the firing house holds
that much money; a negative value refuses while the house holds more than its magnitude:

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

`DontNeedMoney=yes` on the same section skips the test. The value is read every time the shot
is asked for, so a house that earns the money can fire on the next attempt.

Kratos runs it in `TechnoStatus::CanFire_CheckWeapon` at its `TechnoClass::CanFire` hook
(`0x6FC339`, refusal `0x6FCB7E` = ILLEGAL), and its AE can supply the value instead
(`src/Ext/TechnoType/Status/CanFireCheck.cpp`). VERA reads the two weapon keys inside
`kratos_read` and answers them in `sim::combat::fire_error` beside the other arms of that
hook. A Kratos AttachEffect `NoMoneyNoTalk` also supplies the value: when the weapon itself has
no `NoMoneyNoTalk`, the firer's folded AE maximum is used.
