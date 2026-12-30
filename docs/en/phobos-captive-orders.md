---
layout: default
title: "Phobos: orders of a captive"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos: orders of a captive

With [Phobos on](phobos.md#the-phobos-switch) a mind-controlled unit goes on
with its attack-move at once, for its new owner. It drives to the place its old
owner chose, which can take it away from its controller; a new order changes
that. There is no key for this.

In the original, and with Phobos off, the captive stops first. One taken in a
fight still remembers the attack-move: it goes on once it has fought another
target, often one of its former friends. Without one it stays where it was
taken.

Both change the owner in the same way, which ends a move, an attack and a
guarded area but can let an attack-move resume. The original's `CaptureUnit`
(`0x00471D40`) then resets the captive's orders to Guard (`0x00471EA5`).
Phobos replaces that function (hook `0x471D40`,
`src/Ext/CaptureManager/Body.cpp`, Phobos 0.4.0.2) and has no such reset.

A computer player still decides afterwards what to do with its captive. The
capture path of [RA2 Mode](ra2-mode.md) has its own Guard order and is
unchanged.

## Where VERA20K owns it

- `rules/ruleset/lookup.rs` — `captive_keeps_orders`.
- `sim/capture_manager.rs` — `capture_unit_with_ring`.
