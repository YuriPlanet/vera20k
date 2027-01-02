# IgnoreForBaseCenter

`[TechnoType] IgnoreForBaseCenter=` schließt einen Techno-Typ von den Basiszentrum-Berechnungen des Hauses aus. Der Schlüssel ist ein Boolean mit Konstruktordefault `no` (Phobos `Ext/TechnoType/Body.cpp:810`, Deklaration `Body.h:77`, Konstruktor `:515`).

```ini
[BuildingTypes]
[FAKEYARD]
IgnoreForBaseCenter=yes
```

Zwei Verbraucher nutzen das Flag:

- `HouseClass::RecalcCenter` (`0x4FD1CD` / `0x4FD463`, übersprungen von `Ext/House/Hooks.cpp:94-105`): Ein Gebäude mit Flag wird in beiden Durchläufen von `RecalculateBase` (`0x004FD150`) wie eine ungültige Koordinate übersprungen und verlässt Zähler wie Kostengewicht des Zentrums.
- `DisplayClass::ComputeStartPosition` (`0x4AC534`, übersprungen von `Ext/House/Hooks.cpp:111-120`): Ein Start-Techno mit Flag bleibt außerhalb von Summe und Anzahl der Eröffnungsansicht; die Basis-/Ersatzkoordinate bleibt erhalten.

Bei ausgeschaltetem Phobos oder ohne gesetztes Flag sorgt der Default `no` für die ursprüngliche Berechnung.

## Zuständigkeit in VERA20K

- `rules::object_type::ObjectType::phobos_ignore_for_base_center`, gelesen aus jedem TechnoType-Abschnitt.
- `sim::world::house_base::recalculate_house_base_geometry` filtert markierte Gebäude aus der Projektionsliste, sodass Zentrum und Radius denselben zugelassenen Satz sehen.
- `sim::world::camera_home::opening_view_on_player_technos` überspringt markierte Start-Technos vor Summe und Zählung.
- Der Schlüssel geht nur bei aktivem Phobos und mindestens einem gesetzten Typ über den Teil `phobos-ignore-for-base-center-v1` in den Regeln-Digest ein.
