# Subterranean travel height and speed

These Phobos keys set how deep a `Locomotor=Tunnel` unit digs and how fast it
travels underground. The hooks are
`TunnelLocomotionClass_Process_SubterraneanHeight1..3` (`0x728F89`, `0x728FC6`,
`0x728FF2`), `TunnelLocomotionClass_ProcessStateDigging_SubterraneanHeight`
(`0x7295E2`) and `TunnelLocomotionClass_ProcessDigging_SlowdownDistance`
(`0x72958E`). The keys open Phobos for the game; retail data has none.

```ini
[General]
SubterraneanHeight=-256      ; leptons, the stock depth
SubterraneanSpeed=7.5        ; cells/frame, the stock 19 whole leptons/frame

[VEHICLE]
SubterraneanHeight=-384      ; nullable; absent uses [General]
SubterraneanSpeed=5          ; negative or absent uses [General]
```

`SubterraneanHeight` is a Z coordinate in leptons and should stay negative.
Phobos accepts a value above -50 and warns that it can misbehave; VERA keeps the
authored value for configuration identity and play, without a clamp.

`SubterraneanSpeed` goes through Phobos' `INIParser::ReadSpeed`, not the stock
`Speed=` percentage reader: `ReadDouble`, `min(value, 100) * 256 / 100`,
truncate toward zero, then cap at 255. The familiar `7.5` therefore becomes 19
whole leptons/frame (`5` → 12, `10` → 25, `100` → 255). A negative or absent
per-type value falls back to the global value; a global negative or absent value
keeps 19. An explicit zero is a real zero speed.

Only the horizontal `ProcessDigging` step and its arrival test use this value.
The downward `ProcessDugIn`/`ProcessDigging` motion still uses the unit's
`Speed` through `[General] TunnelSpeed`, as in the original game.

While Phobos is off, or no key is present, the Tunnel locomotor keeps the stock
-256 depth and 19-lepton step. A game with the keys or per-type overrides hashes
them under `phobos-subterranean-travel-v1`; a game with none keeps the previous
network identity.

## Compatibility notes

- Phobos temporarily writes the per-type speed into Type+678 and restores it
  around `GetCurrentSpeed`. VERA computes the same value through its own
  whole-lepton speed entry, with the fraction forced to 1.0, and never mutates
  the shared type.
- `SubterraneanSpeed=0` leaves a digger in `ProcessDigging` without advancing,
  because its step and its arrival threshold are both zero. Phobos behaves the
  same way; the keys are authored data, not a speed floor.
