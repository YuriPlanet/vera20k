---
layout: default
title: "Optional Phobos unlimited skirmish colours"
lang: en
support:
  - extension: Phobos
    state: not-ported
    optional: true
---

# Optional Phobos unlimited skirmish colours

In Phobos, `[General] SkirmishUnlimitedColors=yes` lets the spawner use additional
`[Colors]` entries for player colours. VERA20K does not support this setting yet.

```ini
[General]
SkirmishUnlimitedColors=false  ; source default false
```

## What the hook changes

gamemd converts a player colour priority into a runtime colour-scheme index at
`0x0069A310`. Vanilla answers the `SessionClass` table
`[3, 11, 21, 29, 13, 25, 17, 15, 5]`, which covers YR's eight multiplayer
colours plus the default. The scheme list is doubled (two schemes per
`[Colors]` entry), so the priority table's odd index divided by two is the
`[Colors]` entry the player gets: priority 6 selects entry 8.

Phobos writes seven bytes over the function's entry:

```text
mov eax, [esp+4]   ; the passed colour index
shl eax, 1
inc eax
```

In Phobos, priorities 0–3 resolve through table entries 1, 3, 5 and 7 to colour schemes
11, 29, 25 and 15. Those correspond to `[Colors]` entries 5, 14, 12 and 7. From index 4
onward the scheme is `2 * index + 1`. For example, index 6 selects the seventh colour,
`Orange=25,230,255`, in the stock rules.

Phobos applies this mapping to player colours, loading rows, map markers, map-transfer text,
trigger messages and chat. It expects colour indices from the spawner. Lobby priorities can
therefore produce different colours. The Phobos option conflicts with Ares dropdown colours.

In VERA20K, use [skirmish colours](skirmish-colors.md) for additional lobby colours.
Setting `SkirmishUnlimitedColors` in the rules or map has no effect.

## Inactive implementation notes

The notes below describe code outside the current game. Neither a launch option nor a map can activate it.

- `rules/skirmish_colors.rs` — `SkirmishColorMode`, the key read and the
  priority conversion; the vanilla answer stays in `rules/color_scheme.rs`.
- `rules/ruleset.rs` — the immutable mode and its config hash;
  `RuleSet::skirmish_colors()` never answers this mode in a build without the
  feature, so callers carry no `cfg`.
- `app/frontend/skirmish.rs` — the launch `HouseColorMap`.
- `app/frontend/cncnet_spawn.rs` — the spawn.ini colour admission width.
- `app/loading/progress_row.rs` / `pump.rs` / `pump/render.rs` — the loading
  rows, their marker atlas keys and the map-transfer text.
- `app/input/messages.rs` — trigger and network chat colours.

## Residuals

- The skirmish shell lists YR's eight dropdown colours under this mode; the
  feature only changes how a received index resolves, as Phobos documents.
  VERA's [extra lobby colours](skirmish-colors.md) are not listed with the key
  on, because the hook gives every index its own meaning.
- A save records player priorities, not the mode. Loading a save made with the
  feature under the other setting re-resolves the priorities, which is the same
  behaviour as editing the key between sessions.
- `-2` is the lobby's random/observer marker, not an entry: the hook returns `-3`
  for it, which addresses no `[Colors]` entry. VERA clamps it to entry 0, where
  the untouched launcher path would leave the observer on the default scheme.
- An index past the end of `[Colors]` falls back to the default scheme ramp
  instead of reading past the list as the native array would.
