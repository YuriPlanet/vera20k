---
layout: default
title: "Delayed automatic attacks on mind-controlled units"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Delayed automatic attacks on mind-controlled units

This Phobos feature runs in every build. It reads the keys when Phobos plays in
the game (`[General] Phobos=yes`, the Options setting, or a Phobos key in the
game data). A stock game keeps its immediate targeting and retaliation.

In `rulesmd.ini`:

```ini
[General]
MindControl.ThreatDelay=0          ; integer, game frames

[Warhead]                          ; WarheadType
MindControl.ThreatDelay=           ; integer, game frames; unset falls back to [General]
```

`MindControl.ThreatDelay` is read from `[General]` as a plain integer with
default `0`. On a warhead, the key is nullable: an explicit value overrides the
global for that warhead, and an absent or `<default>` value uses the global.
Non-positive delays set no delay.

When a mind-control warhead captures a unit, the victim records the absolute
frame `capture frame + delay`. The delay is applied only when the capture
succeeds, and is cleared when the victim is released from control. There is no
per-frame countdown: the stored frame is compared with the current frame.

While the frame is still in the future, the victim's original side — the house
it belonged to before capture — ignores the victim in automatic target
selection and retaliation checks. The check belongs to the candidate scanner's
or retaliating victim's owner: a house allied with that original owner waits
until the frame expires; other houses are unaffected. The check covers
automatic scans (including AI attack targeting) and automatic retaliation, so
retaliation is delayed too.

Player-ordered attacks and other forced orders bypass the check. Permanent
mind control (the Psychic Dominator, which does not install a controller) is
not delayed and can be attacked immediately, matching Phobos.

The stored expiration frame is serialized with the mind-control link and
resumes after load. Saves from before this field start with frame `0`, so no
delay is pending.

## Compatibility notes

The delay affects automatic target selection and retaliation only; it does not
change manual targeting or non-targeting effects. A negative or zero value
means no delay.