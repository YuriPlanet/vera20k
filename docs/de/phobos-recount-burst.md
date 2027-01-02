# Burst neu zählen

`RecountBurst=` erlaubt einem Schützen, der sein Ziel verlor oder die Waffe
wechselte, einen erhaltenen Burst-Index neu zu zählen und optional den Schuss
neu zu laden.

```ini
[General]
RecountBurst=no

[TankType]
RecountBurst=yes
```

| Schlüssel | Geltungsbereich | Standard |
|---|---|---|
| `RecountBurst=` | `[General]`, `[TechnoType]` | global `no`; Typ `Nullable<bool>` erbt |

Phobos liest den Globalwert in `Ext/Rules/Body.cpp:382` (`Ext/Rules/Body.h:803`)
und den Typwert in `Ext/TechnoType/Body.cpp:1031`. Der Typwert überschreibt
den Globalwert.

## Verhalten

- `TechnoExt::UpdateRecountBurst` (`Ext/Techno/Body.Update.cpp:544-566`,
  aufgerufen aus `OnEarlyUpdate` bei `:22`): aktiviert, kein aktuelles Ziel,
  ein Burst-Index ungleich null mit zuletzt aufgezeichneter Waffe
  `Burst != 0`, und `LastFireBulletFrame + max(ROF, 30)` vergangen: der Index
  wird zurückgesetzt. Die restliche ROF ist
  `trunc(index / burst * ROF * ROFMultiplier) - max(ROF, 30)`; ist sie positiv,
  schreibt der Hook `ChargeTurretDelay = rof` und startet den Nachladetimer
  damit.
- `TechnoClass_FireAt_UpdateWeaponType` (`Ext/Techno/Hooks.Firing.cpp:609-633`,
  Hook `0x6FDD7D`): vor der InLimbo-Ablehnung von FireAt wird bei aktivem
  `RecountBurst`, gewechseltem Waffenabschnitt und Burst-Index ungleich null
  gegen die vorige Waffe neu gezählt. Ein positives
  `trunc(index / burst * ROF * ROFMultiplier) - (frame - lastFireFrame)` lädt
  neu und kehrt ohne Schuss zurück; sonst wird der Index zurückgesetzt. Der
  aktuelle Waffenabschnitt wird bei jedem Aufruf gespeichert.

## Zuständigkeit in VERA20K

- `rules::object_type::ObjectType::phobos_recount_burst`,
  `rules::phobos_globals::PhobosGlobals::recount_burst`.
- `sim::combat::burst::update_phobos_recount_burst`, aufgerufen aus
  `world::techno_ai::common_body::techno_common_post`.
- `sim::combat::world_fire::emit_admitted_fire_with_launch` wendet den
  Waffenwechsel-Zweig vor `emission_stages::pre_launch_hooks` an.
- `Seldom::phobos_last_weapon_type` speichert den letzten Waffenabschnitt.
- Der Digest-Teil `phobos-recount-burst-v1` nennt `RecountBurst` und faltet
  Global- und Typwerte.

## Kompatibilitätshinweise

- Das Nachladen schreibt `ChargeTurretDelay = rof` und startet den Timer,
  entsprechend beiden Phobos-Hook-Stellen; `ChargeTurretTimer` und das
  Tarnungs-Latch während des Nachladens bleiben unberührt.
- Der Waffenwechsel-Zweig speichert die Waffe auch bei ausgeschaltetem
  `RecountBurst`, wie der Hook.
