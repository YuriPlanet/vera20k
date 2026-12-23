---
layout: default
title: "Sprengkopf-Blitzregeln und Kampflicht"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Sprengkopf-Blitzregeln und Kampflicht

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Schlüssel steuern das Kampflicht, das ein Sprengkopf erzeugt: die minimale Spieldetailstufe, ob farbige Blitze ihr folgen, eine zufällige Erzeugungschance und einen schwarzen Blitz. Sie werden in jedem Build gelesen und über den Phobos-Schalter aktiviert.

```ini
[AudioVisual]                 ; rulesmd.ini
CombatLightDetailLevel=0      ; integer, default 0
CombatLightDetailLevel.CheckColored=no ; boolean, default no

[YOURWARHEAD]                 ; a [Warheads] entry
CombatLightDetailLevel=       ; integer, defaults to [AudioVisual]
CombatLightDetailLevel.CheckColored= ; boolean, defaults to [AudioVisual]
CombatLightChance=1.0         ; float or percent, default 1.0
CLIsBlack=no                  ; boolean, default no
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[AudioVisual] CombatLightDetailLevel` | `0` | Niedrigste Spieldetailstufe, auf der ein `Bright=yes`-Blitz erzeugt werden darf |
| `[AudioVisual] CombatLightDetailLevel.CheckColored` | `no` | Ob Blitze mit Farbdeaktivierungsflags ebenfalls dieser Detailstufe folgen |
| `[Warhead] CombatLightDetailLevel` | erbt | Überschreibung pro Sprengkopf; `none` oder leer erbt den globalen Wert |
| `[Warhead] CombatLightDetailLevel.CheckColored` | erbt | Überschreibung pro Sprengkopf; `none` oder leer erbt den globalen Wert |
| `[Warhead] CombatLightChance` | `1.0` | Anteil erzeugter Blitze; `50%` und `0.5` bedeuten dasselbe |
| `[Warhead] CLIsBlack` | `no` | Ersetzt die Farbflags des Blitzes durch `SpotlightFlags::NoColor` (der schwarze Iron-Curtain-Blitz) |

## Phobos-Hook und VERA20K-Zuständigkeit

Phobos `DoFlash_CombatLightOptions` hakt bei `0x48A62E` in `Flash` (`0x48A620`) ein, setzt bei `0x48A668` fort und überspringt den Blitz bei `0x48A6FA` (`src/Misc/Hooks.LightEffects.cpp`). Der Hook ersetzt die ursprüngliche FPS-/Detailprüfung:

- Jeder Blitz fragt die FPS-Grenze ab: Mit Ares lässt Ares `DetailsCurrentlyEnabled` bei `current >= 60 / clamp(GameSpeed, 1, 6)` durch und fragt sonst den nativen Mindestwert; ohne Ares fragt `!Detail::ReduceEffects()` nur den nativen Mindestwert. Der Ares-Zweig bricht bei erfüllter Spielgeschwindigkeitsgrenze ab, ohne den nativen Mindestwert zu fragen. Ohne Phobos bleibt die Originalprüfung unverändert (`detail_level == 0` bricht ab und fragt den Mindestwert nie).
- Zulässig ist der Blitz bei `detailThreshold <= detailLevel && fpsOK` oder `!CheckColored && (originalFlags & 0xF) != 0`; danach gilt weiterhin `Bright=yes` oder erzwungene Erzeugung.
- `CLIsBlack=yes` setzt die gespeicherten Farbflags nach der Zulassungsprüfung auf `1` (`SpotlightFlags::NoColor`); die Farb-Ausnahme oben liest weiterhin die ursprünglichen Flags.
- `CombatLightChance` wird vor der FPS-/Detailabfrage gewürfelt: Mit Phobos und nicht leerem Sprengkopf verbraucht jeder Blitz genau einen `Randomizer::Global`-Zug (`main_rng::random_double`) und wird übersprungen, wenn `CombatLightChance < roll`. Der Standard `1.0` verbraucht den Zug ebenfalls; ein leerer Sprengkopf oder Phobos aus verbraucht keinen.

VERA20K-Zuständigkeiten:

- `rules/phobos_globals.rs` (`PhobosVisuals`): die beiden `[AudioVisual]`-Schlüssel.
- `rules/warhead_type.rs`: die vier Sprengkopfschlüssel, gelesen über `phobos_read`.
- `sim/combat/state.rs`: `CombatLightRequest::phobos_flash_chance_passes`; der Zug selbst läuft in jedem Blitz auslösenden Simulationspfad, damit er im deterministischen Main-RNG-Strom bleibt und nicht in der Darstellung.
- `sim/combat/world_receiver.rs`, `sim/world/trigger_explosion.rs`, `sim/superweapon/`, `sim/world/disk_laser.rs`, `sim/world/ion_blast.rs`, `sim/world/voxel_anim_effects.rs`, `sim/anim_class/bounce.rs`, `sim/crates/effects.rs`, `sim/movement/per_cell.rs`, `sim/trigger_runtime/actions.rs`, `sim/hunter_seeker.rs`: die Chancensperre vor jeder Aussendung einer Impact-Lichtanfrage.
- `app/presentation/combat_lights.rs`: die Phobos-Detail-/Farb-/Schwarz-Zulassung und Materialisierung.

Der Chancenzug beeinflusst nur das sichtbare Ergebnis, verbraucht aber den Main-RNG der Simulation an der Stelle des Blitzes in der Aufrufreihenfolge der Simulation (einschließlich des Hunter-Seeker-Punkts `CallFollowUp::Light` nach den eingereihten Schadensaufrufen), um Phobos' Lage in `Flash` zu entsprechen; die Darstellung liest nur die fertige Anfrage. `CombatLightChance`, `CLIsBlack`, die Detailstufenschlüssel und die beiden `[AudioVisual]`-Standards gehen in den Mehrspieler-Regeldigest ein, während Phobos spielt und ihre effektiven Werte von den Konstruktorstandards abweichen: globale Abweichungen über `phobos-warhead-combat-light-globals-v1`, Abweichungen pro Sprengkopf über `phobos-warhead-combat-light-v1` (`CombatLightChance` wird als `f64`-Bitmuster gehasht). Phobos-Spiele mit Standardwerten und Stock-Spiele behalten ihren bisherigen Digest.