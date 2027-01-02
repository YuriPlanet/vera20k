---
layout: default
title: "Optional Phobos repair step cost"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos repair step cost

This port shares a type's repair-step cost over the fractional
`Strength / RepairStep` count instead of the integer one retail uses, so the
charge follows the health a step actually repairs.

```ini
[General]
FixRepairStepCost=          ; boolean, default false (the hook's integer share)
```

Vanilla `TechnoTypeClass::GetRepairStepCost @ 0x007120D0` divides `Strength`
by `RepairStep` with IDIV at `0x007120EC`, truncating the step count, then
shares `GetCost()` over it and multiplies by `RepairPercent=` at `0x00712101`.
A type whose Strength is not a multiple of RepairStep therefore pays for whole
steps it never repairs: 29 health at `RepairStep=10` pays two steps' share.
Phobos's `0x007120DD` hook divides in floating point instead
(`cost / max(Strength / (double)RepairStep, 1.0)`), then multiplies the
percentage and truncates as before. `RepairStep=0` and a Strength below
RepairStep still charge the one-step floor.

The hook takes the body over even with the key off: its integer branch keeps
the retail step count but multiplies `RepairPercent=` in Phobos's binary64
build, so a share on a rounding boundary can differ from retail's x87 word.
`[General] Phobos=no` keeps the retail code path.

Source: `TechnoTypeClass_GetRepairStepCost` at `0x007120DD`
(`src/Misc/Hooks.BugFixes.cpp`, hook length 6, skip to `0x71210C`) and the
`RulesExt` read `[General] FixRepairStepCost` in `src/Ext/Rules/Body.cpp`.
The key alone turns Phobos on for its game; `[General] Phobos=no` keeps the
retail read.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the `[General]` key, default false.
- `rules/ruleset/country_side.rs` — `fix_repair_step_cost`, which keeps it off
  until `[General] Phobos=` (or the key itself) turns Phobos on.
- `sim/production/production_repair.rs` — `repair_step_cost`, with the retail
  x87 share, the hook's binary64 integer fallback and its binary64 fixed share.

## Compatibility notes

- Only the cost is configurable. The health one repair tick adds still comes
  from `RepairStep` (vt+0xB4, `0x00712120`).
- Retail's own code and a non-SSE2 Phobos build use an x87 word; Phobos's
  SSE2 build (and this port) uses binary64. A share on a rounding boundary can
  therefore differ by one credit: 20 x 15% is 3 here and 2 in retail's word,
  and 100 x 15% is 15 here and 14 in retail's branch below one RepairStep.
  While Phobos plays, switching the precision on enters the config digest, so
  a peer whose switch differs is refused.
