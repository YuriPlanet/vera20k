# Kiste beim Tod abwerfen (`DropCrate`)

Ein `Nullable<Powerup>`, das ein sterbendes Objekt eine Kiste eines festen
`[Powerups]`-Typs auf der Zelle hinterlassen lässt, auf der es stirbt.

## Schlüssel

| Schlüssel | Typ | Standard |
|---|---|---|
| `DropCrate=` | `Nullable<Powerup>` | ungesetzt |

Gelesen: `TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:1446`),
Deklaration `Ext/TechnoType/Body.h:431`, Konstruktor `Body.h:851`. VERA liest es
in `src/rules/phobos_techno_extras.rs`, Eigentümer
`ObjectType::phobos_techno_extras.drop_crate`.

`detail::read<Powerup>` (`Utilities/TemplateDef.h:648-676`) ist ein exakter,
groß-/kleinschreibungsunabhängiger Durchlauf der festen `[Powerups]`-Namenstabelle
(`Powerups::Effects`), daher ist ein unbekannter Name ein Lesefehler und lässt das
Nullable ungesetzt. VERA löst den Namen gegen
`crate::rules::powerups::POWERUP_NAMES` auf – dieselben neunzehn Namen in derselben
Slot-Reihenfolge – und speichert den Slot-Index.

## Verhalten

`TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`) liefert den
Slot des Typs, wenn die Instanz keine instanzbezogene Überschreibung hat, sonst
`-1`. Zwei Aufrufstellen, beide nachdem die Zerstörung eines Technos registriert
wurde:

```cpp
// 0x702E4E, TechnoClass::RegisterDestruction
const int nSelectedPowerup = TechnoExt::GetDropCrateIndex(pVictim);
if (nSelectedPowerup >= 0)
    TechnoExt::TryToCreateCrate(pVictim->Location, static_cast<Powerup>(nSelectedPowerup));

// 0x70337D, HouseClass::RegisterDestruction (the Chronoshift teleport path)
```

`TryToCreateCrate` (`Ext/Techno/Body.cpp:579-656`) rechnet die Position in eine
Zelle um und sucht in Ringen von `currentRange = 0..10` nach außen – die obere
Zeile `y - r` von links nach rechts, die untere Zeile `y + r`, dann die linke und
rechte Spalte dazwischen – und ruft auf jeder Zelle
`MapClass::PlacePowerupCrate @ 0x0056BEC0` auf, bis eine annimmt. VERA besitzt
diesen Aufgerufenen bereits als `sim::crates::place_crate` (`src/sim/crates.rs`):
er rastet die Zelle ein, nimmt den ersten leeren Kistenslot, setzt das Overlay,
bewaffnet `CrateRegen` und schreibt das Powerup-Byte, das die Aufnahme als gewählte
Auswahl liest.

VERA portiert den Zerstörungshaken als
`Simulation::drop_crate_on_destruction` (`src/sim/phobos_drop_crate.rs`), aufgerufen
aus `Simulation::record_the_kill` vor der Tötungsbuchhaltung – der Position
`0x702E4E`. Er bildet die Ring-Suche über `Simulation::place_crate_at` (denselben
`place_crate`-Eigentümer) nach. Der Haken läuft nur, solange `RuleSet::phobos()`
wahr ist; bei `[General] Phobos=no` leert der Ladepfad
`ObjectType::phobos_techno_extras`, und der Digest-Teil `phobos-drop-crate-v1`
nennt `DropCrate` und faltet den Slot jedes Typs, während Phobos spielt. Die
Teleport-Aufrufstelle `HouseClass::RegisterDestruction` (`0x70337D`) hat keinen
eigenen VERA-Eingang; ein Chronoshift, der sein Ziel zerstört, erreicht dieselbe
`record_the_kill`-Transaktion.

## Trigger-Aktion 600 (`SetDropCrate`)

`TActionExt::SetDropCrate` (`Ext/TAction/Body.cpp:690-720`) ist die
instanzbezogene Überschreibung:

```cpp
for (TechnoClass* pTechno : TechnoClass::Array) {
    TagClass* pTag = pTechno->AttachedTag;
    if (!pTag) continue;
    for (TriggerClass* pTrigger = pTag->FirstTrigger; pTrigger; pTrigger = pTrigger->NextTrigger) {
        if (_stricmp(pTrigger->Type->ID, pFiringTrigger->Type->ID) == 0) {
            TechnoExt::DropCrate = Value;
            if (Value == 1) TechnoExt::DropCrateType = Param3;
            break;
        }
    }
}
```

Jedes Techno mit einem Tag, dessen Trigger-Kette einen Trigger enthält, dessen
Type-ID (groß-/kleinschreibungsunabhängig) mit der des feuernden Triggers
übereinstimmt, erhält `DropCrate = Value`; bei Wert `1` wird zusätzlich die rohe
Parameterzahl `Param3` der Aktion als `DropCrateType` gespeichert.
`TechnoExt::GetDropCrateIndex` (`Ext/Techno/Body.Internal.cpp:275-299`) antwortet
danach mit dem Instanzwert, sobald er gesetzt ist (`>= 0`): `1` mit
nichtnegativem `DropCrateType` liefert diesen Slot, jeder andere Wert liefert
keinen; ein ungesetzter Instanzwert (`-1`) fällt auf den Slot von `DropCrate=`
des Typs zurück.

VERA speichert die beiden Instanz-Ganzzahlen in `Seldom::phobos_drop_crate` /
`Seldom::phobos_drop_crate_type` (Standard `-1`, mit der Entität gespeichert und
beim Setzen in den Welt-Hash gefaltet). Der Aktionszweig liegt in
`Simulation::execute_live_trigger_action`
(`src/sim/trigger_runtime/actions.rs`, Art `600`, nur solange Phobos spielt) und
ruft `Simulation::phobos_set_drop_crate` (`src/sim/phobos_drop_crate.rs`) auf;
der Tag-Durchlauf nutzt `TriggerRuntime::object_tag` und
`tag_carries_trigger_type`. Die Authordaten der Aktion laufen in den
Trigger-Tabellen der Karte mit; ihre Wirkung wird als die obigen Entitätsfelder
gespeichert und beim Setzen in den Welt-Hash gefaltet.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` –
  `drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names`,
  `drop_crate_alone_turns_phobos_on_and_names_the_digest_values` und
  `the_phobos_master_switch_off_clears_drop_crate`.
- `src/sim/phobos_drop_crate_tests.rs` – über die Produktions-Zerstörungstransaktion:
  `drop_crate_places_its_powerup_near_the_death_cell`,
  `an_unset_drop_crate_places_nothing` und
  `phobos_master_switch_off_places_no_drop_crate`.
- `src/sim/trigger_runtime_drop_crate_tests.rs` – über die Produktions-
  Aktionsverteilung und Zerstörungstransaktion:
  `action_600_retypes_the_crate_of_a_tagged_techno`,
  `action_600_with_zero_suppresses_the_type_key` und
  `action_600_leaves_an_untagged_techno_on_its_type_key`.
