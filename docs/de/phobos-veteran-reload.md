# Nachladegeschwindigkeit nach Beförderung

`VeteranReload=` und `VeteranEmptyReload=` sind `Nullable<double>`-Multiplikatoren,
die die `StartReloading`-Dauer eines beförderten Objekts skalieren, wenn sein
Rang die Phobos-Zusatzfähigkeit `RELOAD` bzw. `EMPTY_RELOAD` besitzt.

| Schlüssel | Geltungsbereich | Standard |
|---|---|---|
| `VeteranReload=` | `[General]`, `[TechnoType]` | `1.0` (global); Typ erbt global |
| `VeteranEmptyReload=` | `[General]`, `[TechnoType]` | ungesetzt, fällt auf `VeteranReload` zurück |

```ini
[General]
VeteranReload=0.8

[TankType]
VeteranAbilities=RELOAD
EliteAbilities=EMPTY_RELOAD
VeteranReload=0.5
VeteranEmptyReload=1.25
```

Phobos liest die Typwerte in `Ext/TechnoType/Body.cpp:1062-1063`
(`Body.h:293-294`, Konstruktor `Body.h:725-726`) und die Globalwerte in
`Ext/Rules/Body.cpp:388-389` (`Body.h:808-809`). An den beiden
Dauer-Übergaben in `StartReloading`, `0x6FB0CF` (leeres Magazin) und
`0x6FB14C` (normal), lässt `ScaleReloadDurationForVeterancy`
(`Ext/Techno/Hooks.Firing.cpp:1180-1220`) nichtpositive Dauern sowie Rookies
und Ränge ohne passende Fähigkeit unverändert; sonst gilt
`max(1, SafeMultiply(duration, multiplier))` mit auf `i32` begrenztem Produkt.
Der Leermagazin-Zweig fällt von Typ-`VeteranEmptyReload` über globales
`VeteranEmptyReload` auf `VeteranReload` zurück, der normale von Typ- auf
globales `VeteranReload`. Mit ausgeschaltetem Phobos sind beide Schlüssel
wirkungslos.

## Zuständigkeit in VERA20K

- `rules::phobos_globals::PhobosGlobals::{veteran_reload, veteran_empty_reload}`.
- `rules::object_type::ObjectType::{phobos_veteran_reload, phobos_veteran_empty_reload}`.
- `sim::game_entity_state`: `GameEntity::start_reloading_ammo_with_rules` und
  `scale_reload_for_veterancy`; `transport_reloaders::start_reloading_ammo_with_shared`
  nutzt den regelbewussten Einstieg.
- Der Digest-Teil `phobos-veteran-reload-v1` deckt beide Schlüssel ab, wenn
  Phobos aktiv ist und ein Wert vom Standard abweicht.
