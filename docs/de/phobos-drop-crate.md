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
nennt `DropCrate` und faltet den Slot jedes Typs, während Phobos spielt.

## Rest

**Die instanzbezogene Überschreibung ist nicht portiert.**
`TechnoExt::DropCrate` / `DropCrateType` (`Ext/Techno/Body.Internal.cpp:285-295`)
werden nur von der Phobos-Triggeraktion `SetDropCrate=600`
(`Ext/TAction/Body.cpp:690-720`) geschrieben, die VERA nicht implementiert.
Auslöser: eine Karte feuert diese Aktion auf ein markiertes Techno ab. Wirkung: der
Typ-Schlüssel `DropCrate=` entscheidet statt des Aktionsparameters, und eine Aktion
mit `0` („deaktivieren“) wird ignoriert. Häufigkeit: von Moddern erstellte Karten.
Risiko: Es fällt eine Kiste, die die Karte unterdrücken oder umtypisieren wollte.

Die Teleport-Aufrufstelle `HouseClass::RegisterDestruction` (`0x70337D`) hat keinen
eigenen VERA-Eingang; ein Chronoshift, der sein Ziel zerstört, erreicht dieselbe
`record_the_kill`-Transaktion.

## Tests

- `src/rules/phobos_techno_extras_tests.rs` –
  `drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names`,
  `drop_crate_alone_turns_phobos_on_and_names_the_digest_values` und
  `the_phobos_master_switch_off_clears_drop_crate`.
- `src/sim/phobos_drop_crate_tests.rs` – über die Produktions-Zerstörungstransaktion:
  `drop_crate_places_its_powerup_near_the_death_cell`,
  `an_unset_drop_crate_places_nothing` und
  `phobos_master_switch_off_places_no_drop_crate`.
