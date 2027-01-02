# Niedrige Einsatzpriorität

`LowDeployPriority=yes` kennzeichnet eine Einheit, die die Einsatztaste
überspringen darf, wenn die Auswahl auch ein Objekt mit höherer Priorität
enthält.

```ini
[Phobos]
PriorityDeployFiltering=yes

[HARV]
LowDeployPriority=yes
```

## Regel-Schlüssel

`[TechnoType] LowDeployPriority=` (`Valueable<bool>`, Standard `no`,
`Ext/TechnoType/Body.cpp:767`, Deklaration `Body.h:42`). Bei aktivem Phobos
lesen ihn alle Techno-Kategorien.

## Client-Schalter

`[Phobos] PriorityDeployFiltering=`, Standard `yes` (`Phobos.INI.cpp:46`,
gelesen `:94`). Ist er aus, bleibt der Typ-Schlüssel wirkungslos.

## Native-Belege

`ProcessDeployCommand_LowDeployPriority` hakt `0x730D0F` ein
(`Ext/Techno/Hooks.Misc.cpp:931-956`). Bei aktivem Schalter und mehr als einem
ausgewählten Objekt überspringt ein Objekt mit `LowDeployPriority=yes` sein
Einsatzereignis, wenn die geordnete Auswahl irgendein Techno ohne niedrige
Priorität enthält; alle übrigen ausgewählten Objekte setzen wie gewohnt ein.
Eine Einzelauswahl oder eine Auswahl nur niedrig priorisierter Objekte wird
nie gefiltert.

## Zuständigkeit in VERA20K

- `rules::object_type::ObjectType::phobos_low_deploy_priority`.
- `app::persistence::phobos_settings::PhobosClientSettings::priority_deploy_filtering`.
- `app::presentation::state_owners::MatchDisplayToggles::priority_deploy_filtering`.
- `app::input::dispatch::unit_orders::deploy_key_commands_filtered`: nach den
  nativen Zulassungs- und Einsatzfiltern entfernt der Prioritätsfilter nur
  niedrig priorisierte Objekte, solange die Auswahl ein nicht niedrig
  priorisiertes enthält.
- Der Digest-Teil `phobos-low-deploy-priority-v1` nennt `LowDeployPriority`.

## Restpunkte

- Der native Hook prüft das rohe `CurrentObjects`-Array, einschließlich
  Objekten, die der Einsatzlauf ablehnen würde; VERA wendet den Filter auf
  dieselbe geordnete Auswahl an, bevor etwas entfernt wird, daher zählen
  diese Objekte weiterhin als nicht niedrig priorisiert.
- Ein Techno mit unbekanntem Regeltyp nimmt nicht teil; das entspricht dem
  bestehenden Zulassungsverhalten des Einsatzlaufs.
