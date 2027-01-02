# Automatische Gesundheits- und Munitionsumwandlung (`Convert.Health.*`, `Ammo.AutoConvert*`)

Phobos erlaubt einem Foot-Typ, in einen anderen TechnoType umzuwandeln, wenn
sein Gesundheitsverhältnis oder seine Instanzmunition in ein konfiguriertes
Band eintritt. Am Ende von `FootClass_AI` (`Ext/Techno/Hooks.cpp:42-47`, Hook
`0x4DA54E`) läuft zuerst `UpdateWarpInDelay` im Zeitprolog, dann
`UpdateTiberiumEater` ([Tiberiumfresser](phobos-tiberium-eater.md)) und danach
die beiden Umwandlungszweige unten; beide Zweige nutzen denselben
In-Place-Typumwandlungsbesitzer.

```ini
[SOMETECHNO]
Convert.Health=                ; Nullable<TechnoTypeClass*>; <default>/none/<none> löscht, unbekannt behält
Convert.Health.AbovePercent=-1.0   ; Valueable<double>, exklusive untere Verhältnisgrenze
Convert.Health.BelowPercent=-1.0   ; Valueable<double>, inklusive obere Verhältnisgrenze
Ammo.AutoConvertType=          ; Nullable<TechnoTypeClass*>; <default>/none/<none> löscht, unbekannt behält
Ammo.AutoConvertMinimumAmount=-1   ; Valueable<int>, negativ bedeutet unbegrenzt
Ammo.AutoConvertMaximumAmount=-1   ; Valueable<int>, negativ bedeutet unbegrenzt
```

## Verhalten

- **Gesundheitszweig** (`Ext/Foot/Body.cpp:909-927`, `Ext/Techno/Body.cpp:752-759`):
  Sind beide Grenzen negativ, ist der Zweig deaktiviert. Ist `Above > Below`,
  werden sie nicht getauscht; der Leser warnt nur, dass keine Umwandlung
  stattfindet (`Ext/TechnoType/Body.cpp:1197`). Nach Auflösung des Zieltyps
  wandelt der Foot um, wenn `(hp > 0 ? ratio > Above : ratio >= Above) &&
  ratio <= Below` gilt; ein umgekehrtes Paar wandelt daher nie um.
  Gesundheitswert 0 bei Strength 0 liegt im Band.
- **Munitionszweig** (`Ext/Foot/Body.cpp:888-909`): Sind beide Beträge negativ,
  ist der Zweig deaktiviert; das eigene `Ammo=` des Typs muss positiv sein; die
  Instanzmunition muss `(min < 0 || ammo >= min) && (max < 0 || ammo <= max)`
  erfüllen. Ein umgekehrtes Paar ist ein leeres Band und wandelt nie um.
- Der Munitionszweig läuft vor dem Gesundheitszweig. Die Umwandlung nutzt
  denselben In-Place-Typumwandlungsbesitzer wie andere Phobos/Ares-Pfade:
  Identität, Besitzer, Passagiere, Veteranenrang und Zustand bleiben erhalten,
  während die Daten des Zieltyps installiert werden.
- Ziele sind beliebige registrierte TechnoTypes derselben Kategorie; ein
  fehlendes oder unbekanntes Ziel lässt das Objekt unverändert.

## Zuständigkeit in VERA20K

- `rules::phobos_convert::PhobosConvert` hält alle sechs Typschlüssel und
  bewahrt ein umgekehrtes Gesundheitsband wie angegeben, sodass es ein leeres
  Band bleibt; `ObjectType::phobos_convert` stellt sie bereit.
- `Simulation::phobos_ammo_auto_convert` und
  `Simulation::phobos_health_auto_convert` in
  `sim::game_entity::type_conversion` laufen in
  `Simulation::object_ai_visit_one_with_effects` nach `techno_ai_shell`,
  gegated durch `rules.phobos()` und Nicht-Structure-Kategorien.
- `Simulation::phobos_update_tiberium_eater` in `sim::phobos_tiberium_eater`
  läuft am selben Ende vor beiden Umwandlungsaufrufen; `UpdateWarpInDelay`
  läuft im `sim::temporal`-Prolog.
- `health_in_threshold` implementiert den nativen Schwellenvergleich über die
  maskierte x87-Ordnung von `Health::compare_ratio`.
- Der Digest-Teil `phobos-convert-auto-v1` nennt alle acht Schlüssel (die
  sechs hier plus die [Besitzerwechsel-Ziele](phobos-convert-owner.md)) und
  faltet vom Standard abweichende Typwerte, wenn Phobos aktiv ist.
- Regel- und Laufzeittests liegen in `rules::phobos_convert_tests` und
  `sim::game_entity::type_conversion::auto_tests`; die Besitzerwechsel-Tests
  liegen in `sim::game_entity::type_conversion::owner_tests`.
