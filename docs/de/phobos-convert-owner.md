# Besitzerwechsel-Umwandlung (`Convert.HumanToComputer`, `Convert.ComputerToHuman`)

Phobos wandelt einen Foot um, wenn sein Besitzer zwischen einem
menschengesteuerten und einem computergesteuerten Haus wechselt. Der Aufruf
liegt im Foot-Zweig von `TechnoClass_Captured_UpdateTracking @ 0x7015C9`
(`Ext/House/Hooks.cpp:203-300`) und nutzt denselben In-Place-Typumwandlungs-
besitzer wie die anderen Umwandlungspfade.

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Nullable<TechnoTypeClass*>; fehlt/none deaktiviert
Convert.ComputerToHuman=      ; Nullable<TechnoTypeClass*>; fehlt/none deaktiviert
```

## Verhalten

- **Besitzerwechsel.** Die Umwandlung greift nur, wenn sich alter und neuer
  Besitzer in der Menschen-/Computersteuerung unterscheiden. Wechsel von Mensch
  zu Mensch oder Computer zu Computer behalten den Typ, auch wenn die Schlüssel
  gesetzt sind. Mensch zu Computer liest `Convert.HumanToComputer` des alten
  Typs; Computer zu Mensch liest `Convert.ComputerToHuman` des alten Typs.
- **Umwandlung.** Ein konfiguriertes Ziel, das zu einem kompatiblen Typ
  aufgelöst wird, wird über den gemeinsamen In-Place-Typumwandlungsbesitzer
  installiert: Identität, Besitzer, Passagiere, Veteranenrang und Zustand
  bleiben erhalten, während die Daten des Zieltyps installiert werden. Ein
  fehlendes oder unbekanntes Ziel lässt den Typ unverändert.
- **Missionskorrektur.** Auf einen Wechsel von Computer zu Mensch folgt
  `TechnoExt::ChangeOwnerMissionFix` (`Ext/Techno/Body.Internal.cpp:234-260`),
  unabhängig davon, ob ein gültiges Umwandlungsziel installiert wurde. Sie
  liest `ResourceGatherer` und `DefaultToGuardArea` des alten Typs und löscht
  die Gebäudezugang-Suchlatchs `+0x68F` und `+0x690`, während `+0x691` erhalten
  bleibt. Danach überspringt sie die Überschreibung, wenn der Foot noch eine
  aktive Funkverbindung hat, der alte Typ `ResourceGatherer=yes` setzt oder die
  aktuelle Mission Harvest, Sleep, Harmless oder Repair ist. Andernfalls
  überschreibt sie die Mission auf Guard, markiert den nächsten Scan zum
  Verwerfen seines Ziels und reiht `AreaGuard` ein, wenn der alte Typ
  `DefaultToGuardArea=yes` setzt, sonst `Guard`, jeweils mit Sofort-Flag.
- Der Besitzerwechsel-Hook läuft nur, wenn Phobos aktiv ist (`rules.phobos()`).

## Zuständigkeit in VERA20K

- `rules::phobos_convert::PhobosConvert` hält beide Zielschlüssel als nullbare
  Typnamen (`none` löscht); `ObjectType::phobos_convert` stellt sie bereit.
- `Simulation::phobos_convert_on_owner_change` und
  `Simulation::phobos_change_owner_mission_fix` in
  `sim::game_entity::type_conversion` implementieren den Hook. Sie werden von
  `change_owner_impl_inner` in `sim::world::sim_house_ownership` nach der
  automatischen Todes-Besitzerprüfung und vor der Haus-Tracking-Aktualisierung
  aufgerufen, sodass der alte Besitzer beim Lesen der alten Typschlüssel und
  -flags noch installiert ist.
- `BuildingEntryLatches::clear_mission_fix_seeks` in
  `sim::building_entry_state` löscht die beiden Suchlatchs und lässt den
  Latch für den nächstgelegenen begehbaren Eingang unverändert.
- Der Digest-Teil `phobos-convert-auto-v1` nennt beide Schlüssel und faltet vom
  Standard abweichende Typziele, wenn Phobos aktiv ist.
- Regel- und Laufzeittests liegen in `rules::phobos_convert_tests` und
  `sim::game_entity::type_conversion::owner_tests`.

## Restunterschiede

- **Nicht portierte Missionskorrektur-Bytes.** Das native
  `ChangeOwnerMissionFix` löscht außerdem `ShouldScanForTarget` und
  `ShouldGarrisonStructure`. VERA hat für keines der beiden Bytes einen
  Besitzer, daher werden nur `+0x68F` und `+0x690` gelöscht. Auslöser: jeder
  Besitzerwechsel von Computer zu Mensch, der die Missionskorrektur erreicht.
  Wirkung: Die beiden Flags behalten ihre alten Werte. Häufigkeit: einmal pro
  solchem Besitzerwechsel. Folge-Risiko: Zielsuche oder Gebäudebesetzung können
  veralteten Zustand halten, bis diese Flags einen Besitzer erhalten.
