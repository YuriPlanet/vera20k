---
layout: default
title: "Berserk on allies"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Berserk on allies

This Phobos feature runs in every build. It reads the key when Phobos plays in
the game (`[General] Phobos=yes`, the Options setting, or a Phobos key in the
game data). A stock game keeps allied units immune to `Psychedelic=yes`.

In `rulesmd.ini`:

```ini
[CombatDamage]
AllowBerzerkOnAllies=false         ; boolean
```

With `AllowBerzerkOnAllies=yes`, a `Psychedelic=yes` warhead can make allied
units berserk instead of being rejected because the source house is allied
with the target's house. Buildings remain immune to this mind effect, and a
target that is immune to psionics is still rejected.

The warhead's own targeting flags still apply: `AffectsAllies=no` continues to
refuse allied targets, so the switch enables allied berserk only for warheads
that already allow allied hits. When both Phobos and Ares are active, the
Ares house-target check (`CanTargetHouse`) is skipped for `Psychedelic=yes`
warheads, matching Phobos' Ares compatibility hook; without Ares that check is
not present.

The switch affects the `Psychedelic=yes` berserk gate only: it does not make
other mind-control warheads affect allies, and the stock `AffectsAllies=no`,
psionic immunity and building immunity still refuse the target. Because that
Ares `CanTargetHouse` check is skipped as described above, Ares' own
`AffectsOwner=no` cannot refuse a `Psychedelic=yes` warhead while Phobos is
active.

The key is a boolean with default `false`. With Phobos off, or the key left at
its default, the stock ally rejection remains. Its value enters the multiplayer
rules digest when it differs from the default.