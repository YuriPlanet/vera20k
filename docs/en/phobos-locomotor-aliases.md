---
layout: default
title: "Optional Phobos semantic locomotor aliases"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos semantic locomotor aliases

This Phobos feature is ported in every build: `Locomotor=` can name a movement
class in words instead of a braced CLSID. A semantic alias is itself a Phobos
input, so under the default Auto setting it turns Phobos on for the game; a
braced CLSID remains stock and turns nothing on. `[General] Phobos=no` or the
player's Phobos setting Off keeps the alias dormant and leaves the type at the
constructor's Teleport seed.

```ini
[TANK]                         ; rulesmd.ini / artmd.ini type sections
Locomotor=Drive                ; instead of {4A58CF27-E899-11EC-B909-0800200C9A66}
```

The alias is a value without a leading `{`, matched ASCII
case-insensitively, in the shared resolver every TechnoType and WarheadType
read uses (Phobos `Utilities/TemplateDef.h`, `read<CLSID>`):

| Alias | Movement class |
| --- | --- |
| `Drive` | standard ground vehicles (the ground-mover baseline) |
| `Mech` | ground movement with gradual turning and cell-center steps |
| `Walk` | infantry ground movement |
| `Hover` | hovering vehicles (Robot Tank, Hover MLRS) |
| `Rocket` | spawned missiles (V3, Dreadnought) |
| `Fly` | true aircraft (Harrier) |
| `Teleport` | chrono movement (instant relocation) |
| `Jumpjet` | jumpjet hover-flight (Rocketeer, Kirov), not `Fly` |
| `Ship` | naval vessels |
| `Tunnel` | subterranean movement (`TunnelLocomotionClass`, [ares-subterranean.md](ares-subterranean.md)) |

Braced CLSIDs keep working unchanged, and a braced value is never treated as
an alias. DropPod has no VERA movement kind, so its alias and CLSID both resolve to nothing. `Chrono` is not an
alias; it keeps the Teleport constructor seed.

## Where VERA20K owns it

- `rules/locomotor_type.rs`: `kind_from_clsid` tries the CLSID table first,
  then `kind_from_alias` in every build. TechnoType and WarheadType reads
  share that resolver, so both sides accept the same spellings and record the
  alias flag.
- `rules/phobos_switch.rs`: a successful alias notes the synthetic
  `[Locomotor] Alias` input, which turns Phobos on under Auto like any other
  Phobos input.
- `rules/ruleset/loading.rs`: when the setting, `[General] Phobos=no` or the
  absence of any other Phobos input keeps the game off, the owner restores
  alias-selected kinds to the type constructor's Teleport seed. Braced
  CLSIDs never carry that flag and keep their native value.
- `src/rules/locomotor_type.rs`, `src/rules/extension_switch_tests.rs`:
  focused tests cover alias names, braced CLSIDs, the synthetic Phobos input,
  WarheadType resolution and both master-off answers.

With Phobos off, the alias is still parsed but the owner restores its kind to
the constructor seed; a retail game holds no alias, so it resolves exactly as
before.
