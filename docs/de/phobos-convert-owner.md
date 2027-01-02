# Besitzerwechsel-Umwandlung (`Convert.HumanToComputer`, `Convert.ComputerToHuman`)

Phobos wandelt einen Foot um, wenn sein Besitzer zwischen einem
menschengesteuerten und einem computergesteuerten Haus wechselt. Der Aufruf
liegt im Foot-Zweig von `TechnoClass_Captured_UpdateTracking @ 0x7015C9`
(`Ext/House/Hooks.cpp:203-300`) und nutzt denselben In-Place-Typumwandlungs-
besitzer wie die anderen Umwandlungspfade.

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Valueable<TechnoTypeClass*>; none/<none> löscht, unbekannt/<default> behält
Convert.ComputerToHuman=      ; Valueable<TechnoTypeClass*>; none/<none> löscht, unbekannt/<default> behält
```

## Verhalten

- **Äußeres Tor.** Der Foot-Zweig setzt sein `humanAndComputer`-Flag nur, wenn
  der alte Typ `AutoDeath.Behavior=` setzt (ein nullbarer Wert), einen aktiven
  angehängten Effekt trägt, dessen Typ `DiscardOn=OwnerChange` hat, oder einer
  der Schlüssel `Convert.HumanToComputer` / `Convert.ComputerToHuman` zu einem
  Typ aufgelöst wird (ein unbekannter Zielname ist kein aufgelöster Zeiger).
  Fehlt alles davon, laufen weder Umwandlung noch Missionskorrektur.
- **Besitzerwechsel.** Bei gesetztem Tor greift die Umwandlung nur, wenn sich
  alter und neuer Besitzer in der Menschen-/Computersteuerung unterscheiden.
  Wechsel von Mensch zu Mensch oder Computer zu Computer behalten den Typ, auch
  wenn die Schlüssel gesetzt sind. Mensch zu Computer liest
  `Convert.HumanToComputer` des alten Typs; Computer zu Mensch liest
  `Convert.ComputerToHuman` des alten Typs.
- **Umwandlung.** Ein konfiguriertes Ziel, das zu einem kompatiblen Typ
  aufgelöst wird, wird über den gemeinsamen In-Place-Typumwandlungsbesitzer
  installiert: Identität, Besitzer, Passagiere, Veteranenrang und Zustand
  bleiben erhalten, während die Daten des Zieltyps installiert werden. Ein
  fehlendes oder unbekanntes Ziel lässt den Typ unverändert.
- **Missionskorrektur.** Auf einen torpassierten Wechsel von Computer zu Mensch
  folgt `TechnoExt::ChangeOwnerMissionFix` (`Ext/Techno/Body.Internal.cpp:234-260`),
  unabhängig davon, ob das eigene gültige Umwandlungsziel dieser Richtung
  installiert wurde (etwa wenn nur der entgegengesetzte `Convert.*`-Schlüssel
  auflöst oder `AutoDeath.Behavior=` / ein aktiver `DiscardOn=OwnerChange`-Effekt
  das Tor öffnet). Sie liest `ResourceGatherer` und `DefaultToGuardArea` des alten Typs und löscht
  das `ShouldScanForTarget`-Byte (`Foot+0x68A`) sowie die
  Gebäudezugang-Suchlatchs `+0x68F`, `+0x690` und `ShouldGarrisonStructure`
  (`+0x691`), vor jedem frühen Rücksprung. Danach überspringt sie die Überschreibung, wenn der Foot noch eine
  aktive Funkverbindung hat, der alte Typ `ResourceGatherer=yes` setzt oder die
  aktuelle Mission Harvest, Sleep, Harmless oder Repair ist. Andernfalls
  überschreibt sie die Mission auf Guard, markiert den nächsten Scan zum
  Verwerfen seines Ziels und reiht `AreaGuard` ein, wenn der alte Typ
  `DefaultToGuardArea=yes` setzt, sonst `Guard`, jeweils mit Sofort-Flag.
- Der Besitzerwechsel-Hook läuft nur, wenn Phobos aktiv ist (`rules.phobos()`).

## Zuständigkeit in VERA20K

- `rules::phobos_convert::PhobosConvert` stellt beide Zielzeiger bereit;
  `PhobosConvertTargets` löst jeden erreichten Rules-Pass gegen die in diesem
  Pass registrierten Typen auf (`Valueable`-Semantik: `none`/`<none>` löscht,
  unbekannte Namen und `<default>` behalten den früheren Zeiger).
  `ObjectType::phobos_convert` stellt sie bereit.
- `Simulation::phobos_convert_on_owner_change` und
  `Simulation::phobos_change_owner_mission_fix` in
  `sim::game_entity::type_conversion` implementieren den Hook. Sie werden von
  `change_owner_impl_inner` in `sim::world::sim_house_ownership` nach der
  automatischen Todes-Besitzerprüfung und vor der Haus-Tracking-Aktualisierung
  aufgerufen, sodass der alte Besitzer beim Lesen der alten Typschlüssel und
  -flags noch installiert ist.
- `BuildingEntryLatches::clear_mission_fix_seeks` in
  `sim::building_entry_state` löscht `+0x68F`, `+0x690` und `+0x691`;
  `FootPathRuntime::clear_scold_latch` (`sim::components`) löscht das
  `+0x68A`-Byte, das Phobos `ShouldScanForTarget` nennt.
- Der Digest-Teil `phobos-convert-auto-v1` nennt beide Schlüssel und faltet vom
  Standard abweichende Typziele, wenn Phobos aktiv ist.
- Regel- und Laufzeittests liegen in `rules::phobos_convert_tests` und
  `sim::game_entity::type_conversion::owner_tests`.
