# Ton bei Einheitenerstellung (`VoiceCreated`)

Eine `NullableIdx<VoxClass>`-Zeile, die ein fertiggestelltes Fabrikobjekt
spricht, und ein Schalter, der die EVA-Zeile „Einheit bereit“ dagegen
eintauscht.

## Schlüssel

| Schlüssel | Typ | Standard |
|---|---|---|
| `VoiceCreated=` | `NullableIdx<VoxClass>` | ungesetzt |
| `[AudioVisual] IsVoiceCreatedGlobal=` | `Valueable<bool>` | `no` |

Gelesen: `TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:853`),
Deklaration `Ext/TechnoType/Body.h:119`, Konstruktor `Body.h:602`. VERA liest
`VoiceCreated=` in `src/rules/phobos_techno_extras.rs` (Eigentümer
`ObjectType::phobos_techno_extras.voice_created`) und `IsVoiceCreatedGlobal=`
in `RuleSet::phobos_globals` (`Ext/Rules/Body.cpp:306`, Konstruktor
`Ext/Rules/Body.h:738`).

## Verhalten

Zwei Hooks in `HouseClass::UnitFromFactory` (`Ext/House/Hooks.UnitFromFactory.cpp`):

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

- **Bedingungslose EVA-Unterdrückung.** Mit `IsVoiceCreatedGlobal=yes` wird die
  Stock-Zeile `EVA_UnitReady` unterdrückt, auch wenn der erzeugte Typ kein
  `VoiceCreated=` nennt. Die Radar-Annahme läuft weiterhin zuerst.
- **Stimme des erzeugten Objekts.** Bei aktivem Schalter stellt das erzeugte
  Objekt eines menschlichen Besitzers sein `VoiceCreated=` auf sich selbst ein
  (`QueueVoice`). Bei ausgeschaltetem Schalter spielt es positionell am
  Objektstandort für seinen Besitzer (`VocClass::PlayAt`).
- **Lokaler menschlicher Besitzer.** Die Stimme spielt nur für einen
  menschengesteuerten Besitzer (`IsControlledByCurrentPlayer` am
  Produktions-Hook); Computer-Besitzer bleiben stumm.
- **Leerer Schlüssel.** Ein leeres `VoiceCreated=` gilt als ungesetzt; wie der
  native Nullable-Wert „keine Stimme“ ist es unhörbar und deaktiviert den
  Stimmenzweig.

VERA verteilt die Hooks auf Simulation und App:

- `sim::production::production_placement::emit_voice_created` sendet die Zeile
  selbst, unter demselben `owner_is_human`-Gate wie die `EVA_UnitReady`-Anfrage:
  `SimSoundEvent::UnitVoiceRequested` für den `QueueVoice`-Zweig und
  `SimSoundEvent::VocAt` (positionelles `VocClass::PlayAt`) sonst. Beide
  mobilen Ausgabewege rufen sie auf: `place_production_with_overlays` und den
  Per-Fabrik-Auslieferungspfad (`sim::production::per_factory`).
- Der `SimSoundEvent::UnitComplete`-Zweig in
  `app::match_runtime::sound_dispatch` lässt die `EVA_UnitReady`-Anfrage und
  ihre Barrierefreiheitszeile bei `IsVoiceCreatedGlobal=yes` entfallen, nachdem
  die Radar-Annahme bereits gelaufen ist.
- Der Digest-Teil `phobos-voice-created-v1` nennt `IsVoiceCreatedGlobal` und
  `VoiceCreated` und faltet den Schalter sowie vom Standard abweichende
  Typwerte, wenn Phobos spielt.

## Zuständigkeit in VERA20K

- `src/rules/phobos_techno_extras.rs`: `PhobosTechnoExtras::from_section` liest
  `VoiceCreated=`.
- `src/rules/object_type.rs` und `src/rules/object_type/reader.rs`:
  `ObjectType::phobos_techno_extras` speichert den Typwert; der `!phobos`-Zweig
  beim Laden leert ihn.
- `src/rules/phobos_globals.rs`: `PhobosGlobals::is_voice_created_global` liest
  `[AudioVisual] IsVoiceCreatedGlobal=`; der `!phobos`-Zweig und
  `rules_digest_default` setzen ihn zurück.
- `src/sim/production/production_placement.rs` und
  `src/sim/production/per_factory.rs`: das fertige mobile Objekt sendet seine
  Stimme.
- `src/app/match_runtime/sound_dispatch.rs`: `UnitComplete`-Unterdrückung und
  `UnitVoiceRequested`-Weiterleitung.

## Restunterschiede

- **Vox-Auflösung zur Parse-Zeit.** Nativ wird der Name beim Lesen in einen
  Vox-Index umgewandelt (`NullableIdx<Lookuper>::Read`,
  `Utilities/TemplateDef.h:1878-1895`); VERA hat zur Regel-Parse-Zeit keine
  Vox-Registry, daher bleibt der **Name** erhalten und wird bei der Nutzung
  aufgelöst — dasselbe verzögerte Nachschlagen (DRIFT), das
  `[CrateRules] HealCrateSound=` dokumentiert.
- **`IsControlledByCurrentPlayer` vs. `IsHumanPlayer`.** Der zweite native Hook
  nutzt den Controller-Test; VERA verwendet dasselbe `owner_is_human`-Gate wie
  die EVA-Zeile. Die beiden unterscheiden sich nur bei einem mental
  kontrollierten Fabrikbesitzer.
- **Leeres `VoiceCreated=`.** Nativ setzt der Nullable den Index `-1` (ein
  explizites „keine Stimme“); VERA behandelt einen leeren Read als ungesetzt.
  Beide sind unhörbar; nur das `isset()`-Gate unterscheidet sich und hat ohne
  abzuspielenden Ton keine Wirkung.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` — Reader, Schalter, Digest und
  Master-Schalter-aus-Kontrollen.
- `sim::production::placement_tests` — Stimme der mobilen
  `Place_Production`-Ausgabe für beide globalen Zweige, ungesetzten Schlüssel
  und Besitzer-Gate.
- `sim::production::per_factory::tests` — Stimme der Per-Fabrik-Auslieferung.
- `app::match_runtime::sound_dispatch::tests` — `EVA_UnitReady`-Unterdrückung
  und Radar-Reihenfolge.
