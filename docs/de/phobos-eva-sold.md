# Verkaufs-EVA-Cue (`EVA.Sold`) und Typ-`SellSound`

Phobos ersetzt die Stock-Verkaufszeilen durch `EVA.Sold` des verkauften Typs
und den Stock-Verkaufssound durch dessen `SellSound`. Der Foot-Zweig hakt
`FootClass_Sell` bei `0x4D9F7B` (`Ext/Building/Hooks.Selling.cpp:18-21`) für
eine Einheit oder ein Flugzeug unter `IsControlledByCurrentPlayer` ein; der
Gebäude-Zweig hakt `BuildingClass_Mi_Selling_EVASold_UndeploysInto` bei
`0x449CC1` (`:63-79`) unter `IsOwnedByCurrentPlayer` ein, wenn
`(!ArchiveTarget || !UndeploysInto)` gilt, und ersetzt das Stock-
`EVA_StructureSold` (so wird auch ein Konstruktionshof angekündigt, der
verkauft statt neu entfaltet wird). Der Stufe-1-Sound-Hook
`BuildingClass_Mi_Selling_PlaySellSound` bei `0x44A7CF` (`:81-94`) ersetzt
den Stock-Verkaufssound durch den Typ-`SellSound`. Der Upgrade-Erstattungs-Hook
`BuildingClass_Mi_Selling_EVASold_Plug` bei `0x44AB22` (`:104-120`)
überspringt bei jedem Upgrade-Pop unkonditional das Stock-
`VoxClass::PlayEVA(EVA_StructureSold)` (sein Ersatz-Cue ist nicht
einkompiliert); nur der Hauptverkauf bei `0x449CC1` kündigt an.

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>, eine [DialogList]-Identität
SellSound=     ; NullableIdx<VocClass>, ein [SoundList]-Sound
```

## Verhalten

- **Fehlender Schlüssel.** `EVA.Sold` spielt die Stock-Zeile:
  `EVA_UnitSold` für einen verkauften Foot, `EVA_StructureSold` für ein
  verkauftes Gebäude. `SellSound` fällt auf `[AudioVisual] SellSound=`
  zurück.
- **Benannter Cue.** `EVA.Sold` wird gegen den festen EVA-Katalog, `SellSound`
  gegen den festen Sound-Katalog aufgelöst (Groß-/Kleinschreibung egal, die
  Katalogschreibung wird gespeichert). Die aufgelöste Identität ersetzt den
  Stock-Cue. `SellSound` spielt mit `VocClass::PlayAt` am Ort des verkauften
  Objekts; mit ausgeschaltetem Phobos behält der Foot-Verkauf den globalen
  Stock-Cue.
- **Unbekannter Name.** Ein Name, den der Katalog nicht definiert, ist ein
  nativer Parse-Fehler und behält den bisherigen Zustand je Rules-Pass:
  ungesetzt, wenn ihn kein früherer Pass setzte (Stock-Zeile/globaler Fallback),
  oder den gültigen Zustand des früheren Passes, wenn ein späterer Map-/Modus-
  Pass einen unbekannten Cue nennt.
- **Explizite Stille.** `none` und `<none>` entsprechen nativem
  `INIClass::IsBlank`, speichern `-1` und schalten den Cue stumm; eine erhaltene
  vorhandene leere Projektion speichert ebenfalls `-1`. Ein Katalogeintrag
  namens `none` gewinnt, weil `FindIndex` vor `IsBlank` läuft. Der Textparser
  von gamemd verwirft `Key=`, daher entspricht eine in der Datei leere Zeile
  normalerweise einem fehlenden Schlüssel und behält den Stock-Cue.
- **Lokaler Besitzer.** Die Foot-Zeile und der Foot-Verkaufssound werden nur
  für den menschlichen Spieler des Besitzers ausgelöst
  (`HouseClass::IsHumanPlayer @ 0x0050B6F0` an der Verkaufsstelle); die App
  wendet denselben Lokalbesitzer-Test auf die Gebäudezeile und den
  typautorisierten Foot-Cue an. Der Verkauf eines anderen Hauses bleibt stumm.
- **Upgrade-Erstattungsbesuche.** Bei aktivem Phobos löst das Entfernen eines
  Gebäude-Upgrades zur Erstattung weder die Stock- noch die benutzerdefinierte
  Verkaufs-EVA-Zeile aus; der abschließende Hauptverkauf kündigt weiter einmal
  an.
- **Phobos-Schalter.** Jeder Schlüssel aktiviert Phobos allein. Mit
  `[General] Phobos=no` (oder der Phobos-Einstellung des Spielers aus) werden
  beide Felder geleert und die Stock-Cues spielen.

## Zuständigkeit in VERA20K

- `ObjectType::phobos_eva_sold` (`rules::object_type`) speichert ungesetzt,
  explizite Stille oder den geschriebenen Namen.
  `IniSection::read_string_presence` in `rules::ini_value` liest die rohe
  Schreibweise für reine Rules-Projektionen.
- `EvaRegistry::read_phobos_nullable_reference` in `rules::sound_ini` faltet
  jeden projizierten Rules-Pass nach nativer
  `NullableIdx<VoxClass>::Read`-Semantik: zuerst Katalogsuche, dann `IsBlank`
  (`none`/`<none>`) als `-1`, und ein unbekannter Name behält den Zustand des
  vorherigen Passes. `RuleSet::bind_type_eva_references` in
  `rules::ruleset::loading` bindet den Wert jedes Typs nach dessen Readern,
  während Phobos spielt.
- `PhobosTechnoExtras::sell_sound` (`rules::phobos_techno_extras`) liest die
  rohe `SellSound`-Schreibweise; `RuleSet::bind_type_sound_references` löst sie
  gegen `SoundRegistry` mit derselben Nullable-/Schichtsemantik auf, und
  `ObjectType::phobos_sell_sound` stellt sie den Verkaufspfaden bereit.
- `sim::production::production_sell::foot_on_sold` sendet
  `SimSoundEvent::HouseEvaNamed { owner, event }` für einen benannten
  Foot-Cue, sendet nichts bei expliziter Stille und behält
  `SimSoundEvent::HouseEva` mit `EVA_UnitSold`, wenn nichts gesetzt ist. Unter
  Phobos sendet es `SimSoundEvent::VocAt` an der Foot-Position mit dem Typ-
  `SellSound` oder dem globalen Fallback (stumm bei explizitem `none`); mit
  ausgeschaltetem Phobos behält es `SimSoundEvent::WallSold`.
- `sim::production::production_sell::sale_sounds` wählt am Gebäudeort den Typ-
  `SellSound` (oder den globalen Fallback, stumm bei explizitem `none`).
  `sell_stage_zero` unterdrückt die Upgrade-Erstattungs-
  `SimSoundEvent::StructureSold`, während Phobos spielt, und `sell_complete`
  sendet `StructureSold`, wenn `!undeploys || (rules.phobos() &&
  entity.archive_target().is_none())`.
- `app::match_runtime::sound_dispatch` löst `EVA.Sold` des verkauften
  Gebäudetyps für `SimSoundEvent::StructureSold` auf: Es leitet den
  Ersatz-Cue weiter, überspringt bei expliziter Stille sowohl HUD-Text als
  auch Stimme oder nutzt `EVA_StructureSold`; der `HouseEvaNamed`-Zweig leitet
  den typautorisierten Foot-Cue unter dem EVA-Audio-Gate für den lokalen
  Besitzer weiter.
- Der Digest-Teil `phobos-eva-sold-v1` nennt `EVA.Sold` und
  `phobos-sell-sound-v1` (ans Ende von `LATER_PARTS` angehängt) nennt
  `SellSound`; beide falten vom ungesetzten Standard abweichende Typwerte,
  wenn Phobos spielt.
- Regressionstests: `rules::phobos_eva_sold_tests`,
  `rules::phobos_techno_extras_tests`,
  `sim::production::production_sell::unit_sale_tests`,
  `sim::production::production_sell::considered_vehicle_sale_sound_tests`,
  `sim::production::building_upgrade_sale_tests` und
  `app::match_runtime::sound_dispatch::tests`.

## Eigenständiger RuleSet-Builder

- **Direkte `RuleSet::from_ini`-Aufrufer.** Ein Test oder Werkzeug, das ein
  `RuleSet` direkt aus einer INI baut, ohne den
  `bind_type_audio_references`-Durchgang aufzurufen, behält die geschriebenen
  `EVA.Sold`- und `SellSound`-Schreibweisen ohne Katalog-Normalisierung,
  Ablehnung unbekannter Namen oder `none`/Katalog-Vorrang. Produktionsladungen
  führen die Binder immer aus, und Tests für diese Fälle rufen sie direkt auf;
  dies ist eine API-Grenze des eigenständigen Builders, kein Spielpfad.
