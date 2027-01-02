# Sound on unit creation (`VoiceCreated`)

A `NullableIdx<VoxClass>` line that a factory's completed object speaks, and a
switch that trades the EVA "unit ready" line for it.

## Keys

| Key | Type | Default |
|---|---|---|
| `VoiceCreated=` | `NullableIdx<VoxClass>` | unset |
| `[AudioVisual] IsVoiceCreatedGlobal=` | `Valueable<bool>` | `no` |

Read: `TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:853`),
declaration `Ext/TechnoType/Body.h:119`, constructor `Body.h:602`. VERA reads
`VoiceCreated=` in `src/rules/phobos_techno_extras.rs` (owner
`ObjectType::phobos_techno_extras.voice_created`) and
`IsVoiceCreatedGlobal=` in `RuleSet::phobos_globals` (`Ext/Rules/Body.cpp:306`,
constructor `Ext/Rules/Body.h:738`).

`PhobosTechnoExtras::voice_created` stores `Option<Option<String>>`: `None`
unset, `Some(None)` native `-1` (a present blank, `none` or `<none>`), and
`Some(Some(name))` a resolved sound id. After the type readers run,
`RuleSet::bind_type_sound_references` resolves the name through
`SoundRegistry::read_phobos_nullable_reference` against the fixed sound
catalog, replaying every projected rules pass; an unknown name keeps the
previous pass's state.

## Behavior

Two hooks in `HouseClass::UnitFromFactory` (`Ext/House/Hooks.UnitFromFactory.cpp`):

```cpp
// 0x4FB63A, replacing VoxClass::Play(EVA_UnitReady)
if (!RulesExt::Global()->IsVoiceCreatedGlobal.Get())
    VoxClass::Play(GameStrings::EVA_UnitReady);

// 0x4FB64B
if (pThisTechno->Owner->IsControlledByCurrentPlayer() && pThisTechnoType->VoiceCreated.isset())
{
    if (RulesExt::Global()->IsVoiceCreatedGlobal.Get())
        pThisTechno->QueueVoice(pThisTechnoType->VoiceCreated);
    else
        VocClass::PlayAt(pThisTechnoType->VoiceCreated, pThisTechno->Location);
}
```

- **Unconditional EVA suppression.** With `IsVoiceCreatedGlobal=yes` the stock
  `EVA_UnitReady` line is suppressed even when the produced type names no
  `VoiceCreated=`. Radar acceptance still runs first.
- **Produced-object voice.** With the switch on, a human owner's produced
  object queues its `VoiceCreated=` on itself (latched voice). With the switch
  off it plays positionally at the object's location for its owner.
- **Local current player.** The voice plays only when the owner passes
  `HouseClass::IsControlledByCurrentPlayer @ 0x0050B6F0` at the production
  hook: in a skirmish or network game only the local current player's house
  qualifies; in a Campaign it admits `IsHumanPlayer` or `PlayerControl`.
  Computer and other-human owners stay silent.
- **Blank or explicit silence.** A present blank `VoiceCreated=`, `none` or
  `<none>` stores native `-1` (`Some(None)`); `isset()` is true, but
  both `QueueVoice(-1)` and `PlayAt(-1)` are inaudible. VERA emits no sound
  event for `Some(None)`, which has the same audible result.

VERA spreads the hooks across the simulation and app layers:

- `sim::production::production_placement::emit_voice_created` emits the line
  itself, under the same `house_is_human_player` gate (`0x0050B6F0`) as the
  `EVA_UnitReady` request: `SimSoundEvent::UnitVoiceRequested` for the
  `QueueVoice` arm and `SimSoundEvent::VocAt` (positional `VocClass::PlayAt`)
  otherwise. Both mobile output owners call it:
  `place_production_with_overlays` and the per-factory delivery path
  (`sim::production::per_factory`).
- `app::match_runtime::sound_dispatch`'s `SimSoundEvent::UnitComplete` arm
  drops the `EVA_UnitReady` request and its accessibility row when
  `IsVoiceCreatedGlobal` is on, after radar acceptance has already run.
- Digest part `phobos-voice-created-v1` names `IsVoiceCreatedGlobal` and
  `VoiceCreated` and folds the switch and per-type values differing from their
  defaults when Phobos plays.

## Where VERA20K owns it

- `src/rules/phobos_techno_extras.rs`: `PhobosTechnoExtras::from_section`
  reads `VoiceCreated=` into raw spelling/presence state;
  `src/rules/sound_ini.rs` (`read_phobos_nullable_reference`) and
  `src/rules/ruleset/loading.rs` (`bind_type_sound_references`) resolve it
  against the fixed sound catalog after the type readers run.
- `src/rules/object_type.rs` and `src/rules/object_type/reader.rs`:
  `ObjectType::phobos_techno_extras` stores the type value; the `!phobos`
  loading branch clears it.
- `src/rules/phobos_globals.rs`: `PhobosGlobals::is_voice_created_global`
  reads `[AudioVisual] IsVoiceCreatedGlobal=`; the `!phobos` loading branch and
  `rules_digest_default` reset it.
- `src/sim/production/production_placement.rs` and
  `src/sim/production/per_factory.rs`: the completed mobile product emits its
  voice.
- `src/app/match_runtime/sound_dispatch.rs`: `UnitComplete` suppression and
  `UnitVoiceRequested` forwarding.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` — reader, blank/explicit-`none`
  state, catalog binding, switch, digest and master-switch-off controls.
- `sim::production::placement_tests` — mobile `Place_Production` output voice
  for both global arms, unset key and current-player gate.
- `sim::production::per_factory::tests` — per-factory delivery output voice.
- `app::match_runtime::sound_dispatch::tests` — `EVA_UnitReady` suppression and
  radar ordering.
