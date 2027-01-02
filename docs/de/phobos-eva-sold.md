# Verkaufs-EVA-Cue (`EVA.Sold`)

Phobos ersetzt die Lagerverkaufszeilen durch `EVA.Sold` des verkauften Typs.
Der Foot-Zweig hakt `FootClass_Sell` bei `0x4D9F7B` ein
(`Ext/Building/Hooks.Selling.cpp:18-21`) und gilt für eine Einheit oder ein
Flugzeug unter `IsControlledByCurrentPlayer`; der Gebäude-Zweig hakt
`BuildingClass_Mi_Selling_EVASold_UndeploysInto` bei `0x449CC1` (`:73-79`)
für ein nicht abbrechendes Gebäude unter `IsOwnedByCurrentPlayer` ein und
ersetzt das Stock-`EVA_StructureSold`.

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>, eine [DialogList]-Identität
```

## Verhalten

- **Fehlender Schlüssel.** Die Stock-Zeile wird abgespielt: `EVA_UnitSold`
  für einen verkauften Foot und `EVA_StructureSold` für ein verkauftes
  Gebäude.
- **Benannter Cue.** Der Name wird gegen den festen EVA-Katalog aufgelöst
  (Groß-/Kleinschreibung egal, die Katalogschreibung wird gespeichert). Die
  aufgelöste `[DialogList]`-Identität ersetzt die Stock-Zeile.
- **Unbekannter Name.** Ein Name, den der Katalog nicht definiert, lässt das
  Feld ungesetzt, sodass die Stock-Zeile abgespielt wird.
- **Explizite Stille.** Ein erhalten gebliebener vorhandener leerer Wert
  speichert das native `-1` und schaltet die Zeile stumm. Der Textparser von
  gamemd verwirft `Key=`, daher entspricht eine in der Datei leere Zeile
  normalerweise einem fehlenden Schlüssel und behält die Stock-Zeile; der
  Stille-Zweig dient erhaltenen Projektionen, die leere Werte bewahren.
- **Lokaler Besitzer.** Die Foot-Zeile wird nur für den menschlichen Spieler
  des Besitzers ausgelöst (`HouseClass::IsHumanPlayer @ 0x0050B6F0` an der
  Verkaufsstelle); die App wendet denselben Lokalbesitzer-Test auf die
  Gebäudezeile und den typautorisierten Foot-Cue an. Der Verkauf eines anderen
  Hauses bleibt stumm.
- **Phobos-Schalter.** Der Schlüssel aktiviert Phobos allein. Mit
  `[General] Phobos=no` (oder der Phobos-Einstellung des Spielers aus) wird
  das Feld geleert und die Stock-Zeilen spielen.

## Zuständigkeit in VERA20K

- `ObjectType::phobos_eva_sold` (`rules::object_type`) speichert ungesetzt,
  explizite Stille oder den geschriebenen Namen.
  `IniSection::read_string_presence` in `rules::ini_value` liest die
  Anwesenheit, ohne ein Leerzeichen in einer erhaltenen Projektion zu
  Abwesenheit zu machen.
- `EvaRegistry::read_phobos_nullable_reference` in `rules::sound_ini` löst
  einen vorhandenen Wert gegen `[DialogList]` auf;
  `RuleSet::bind_type_eva_references` in `rules::ruleset::loading` bindet den
  Wert jedes Typs nach dessen Readern, während Phobos spielt.
- `sim::production::production_sell::foot_on_sold` sendet
  `SimSoundEvent::HouseEvaNamed { owner, event }` für einen benannten
  Foot-Cue, sendet nichts bei expliziter Stille und behält
  `SimSoundEvent::HouseEva` mit `EVA_UnitSold`, wenn nichts gesetzt ist.
- `app::match_runtime::sound_dispatch` löst `EVA.Sold` des verkauften
  Gebäudetyps für `SimSoundEvent::StructureSold` auf: Es leitet den
  Ersatz-Cue weiter, überspringt bei expliziter Stille sowohl HUD-Text als
  auch Stimme oder nutzt `EVA_StructureSold`; der `HouseEvaNamed`-Zweig leitet
  den typautorisierten Foot-Cue unter dem EVA-Audio-Gate für den lokalen
  Besitzer weiter.
- Der Digest-Teil `phobos-eva-sold-v1` nennt `EVA.Sold` und faltet vom
  ungesetzten Standard abweichende Typwerte, wenn Phobos spielt.
- Regressionstests: `rules::phobos_eva_sold_tests`,
  `sim::production::production_sell::unit_sale_tests` und
  `app::match_runtime::sound_dispatch::tests`.

## Eigenständiger RuleSet-Builder

- **Direkte `RuleSet::from_ini`-Aufrufer.** Ein Test oder Werkzeug, das ein
  `RuleSet` direkt aus einer INI baut, ohne den
  `bind_type_audio_references`-Durchgang aufzurufen, behält den geschriebenen
  `EVA.Sold`-Namen ohne Katalog-Normalisierung oder Ablehnung unbekannter
  Namen. Produktionsladungen führen den Binder immer aus, und Tests für
  unbekannte Namen rufen ihn direkt auf; dies ist eine API-Grenze des
  eigenständigen Builders, kein Spielpfad.
