# Einsatzfilter (`LowDeployPriority`, `HighDeployPriority`, `DeployForbidTypes`)

Der Phobos-Einsatzfilter beschränkt eine Mehrfachauswahl auf die Typen mit der
höchsten Priorität oder überspringt einen Typ, dessen `DeployForbidTypes` einen
beliebigen ausgewählten Typ nennt, einschließlich seines eigenen Typs.

```ini
[Phobos]
PriorityDeployFiltering=yes

[HARV]
LowDeployPriority=yes

[APOC]
HighDeployPriority=yes
DeployForbidTypes=HARV,CMIN
```

## Regel-Schlüssel

- `[TechnoType] LowDeployPriority=` (`Valueable<bool>`, Standard `no`,
  `Ext/TechnoType/Body.cpp:767`, Deklaration `Body.h:42`).
- `[TechnoType] HighDeployPriority=` (`Valueable<bool>`, Standard `no`,
  `Ext/TechnoType/Body.cpp:769`, Deklaration `Body.h:48`).
- `[TechnoType] DeployForbidTypes=` (`ValueableVector<TechnoTypeClass*>`,
  Standard leer, `Ext/TechnoType/Body.cpp:770`, Deklaration `Body.h:49`).

Bei aktivem Phobos lesen sie alle Techno-Kategorien. `DeployForbidTypes` enthält
kommagetrennte Typnamen; leere, `none`- und unbekannte Namen werden beim Binden
an die vollständige Typtabelle übersprungen.

## Client-Schalter

`[Phobos] PriorityDeployFiltering=`, Standard `yes` (`Phobos.INI.cpp:46`,
gelesen `:94`). Ist er aus, laufen die Hoch-/Niedrigprioritätsregeln nicht;
`DeployForbidTypes` gilt weiterhin.

## Native-Belege

`ProcessDeployCommand_DeployFilter` hakt `0x730D0F` ein
(`Ext/Techno/Hooks.Misc.cpp:941-993`). Bei mehr als einem ausgewählten Objekt
sammelt er jeden ausgewählten Techno-Typ und bildet den Auswahlrang: `1`, wenn
ein Typ `HighDeployPriority=yes` hat; sonst `0`, wenn ein Typ kein
`LowDeployPriority=yes` hat; sonst `-1` (alle niedrig). Für jedes aktuelle
Objekt:

- steht ein beliebiger ausgewählter Typ (einschließlich des eigenen Typs des
  aktuellen Objekts) in seinen `DeployForbidTypes`, wird sein Einsatzereignis
  unabhängig vom Client-Schalter übersprungen;
- bei `PriorityDeployFiltering=yes` überspringt Rang `1` Objekte ohne
  `HighDeployPriority=yes`, und jeder Rang `>= 0` überspringt Objekte mit
  `LowDeployPriority=yes`.

Eine Einzelauswahl wird nie gefiltert; eine Auswahl nur niedrig priorisierter
Objekte hat Rang `-1` und wird nicht übersprungen.

## Zuständigkeit in VERA20K

- `rules::object_type::ObjectType::phobos_low_deploy_priority`,
  `phobos_high_deploy_priority` und `phobos_deploy_forbid_types`.
- `rules::ruleset::loading`: `bind_phobos_type_lists` löst
  `DeployForbidTypes` nach der vollständigen Typliste in kanonische Typ-IDs auf.
- `app::persistence::phobos_settings::PhobosClientSettings::priority_deploy_filtering`.
- `app::presentation::state_owners::MatchDisplayToggles::priority_deploy_filtering`.
- `app::input::dispatch::unit_orders::deploy_key_commands_filtered`: nach den
  nativen Zulassungs- und Einsatzfiltern bildet `deploy_priority_snapshot` den
  Rang und die Typen der rohen Auswahl, und `deploy_filter_skips` wendet
  `DeployForbidTypes` und den Prioritätsschalter an.
- Der Digest-Teil `phobos-low-deploy-priority-v1` nennt alle drei Schlüssel und
  faltet jeden Typ mit einem vom Standard abweichenden Wert, während Phobos
  spielt.

Die rohe geordnete Auswahl zählt jedes ausgewählte Objekt, einschließlich
Objekten, die der Einsatzlauf ablehnen würde; ein Objekt, dessen Typ in den
Regeln fehlt, behält `HighDeployPriority=no`, `LowDeployPriority=no` und eine
leere Verbotsliste.
