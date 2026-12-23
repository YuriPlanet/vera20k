---
layout: default
title: "Gebäude-Salven, Wegpunkte und Klonstrom"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Gebäude-Salven, Wegpunkte und Klonstrom

VERA20K übernimmt drei Phobos-Steuerungen für Gebäude: spätere Salvenschüsse
können die Verzögerung des Ladeanimations-Angriffs überspringen, Gebäude
können in den Planungsmodus eintreten, und eine Klonquelle kann bei niedrigem
Strom weiter klonen. Jeder Build enthält den Code. `BuildingWaypoints`,
`Cloning.Powered` und der ART-Schlüssel `IsAnimDelayedBurst` sind alle
Phobos-Eingaben; jede einzelne schaltet Phobos ein, während
`[General] Phobos=no` alle drei ausgeschaltet hält.

## Salvenschüsse ohne Aufladung

`IsAnimDelayedFire=` hält den Schuss eines Gebäudes hinter seiner
`SpecialAnim`. `IsAnimDelayedBurst=` entscheidet, ob diese Aufladung auch bei
jedem Schuss einer Salve abläuft, nicht nur beim ersten.

```ini
[BuildingType]                  ; artmd.ini
IsAnimDelayedFire=yes
DelayedFireDelay=15
IsAnimDelayedBurst=true         ; Boolean, Standard true
```

`true` ist das Originalverhalten: jeder Salvenschuss lädt auf. Bei `false` lädt
der erste Schuss (`CurrentBurstIndex == 0`) weiterhin auf, und jeder spätere
Schuss feuert sofort, nachdem der Salvenindex weitergeschaltet wurde. Ohne
`IsAnimDelayedFire=yes` hat der Schlüssel keine Wirkung. Der Weiterleitungsstrahl
eines Prismaturms ist eine eigene fest codierte Verzögerung und erreicht diesen
Zweig nie. Phobos liest die feste ART-Datei beim Aufbau des Schalters, daher
schaltet dieser Schlüssel Phobos allein ein; bei `[General] Phobos=no` bleibt
der Wert im ART-Register erhalten, aber das Original-Ladeverhalten gilt weiter.

Phobos hakt `BuildingClass::Mission_Attack_AnimDelayedFire` bei `0x0044B630` ein;
bei `CurrentBurstIndex != 0` und ausgeschaltetem Flag springt es zu `FireAt`
(`0x0044B6C4`) statt zum Original-Arm. VERA liest den nativen Salvenindex aus
`weapon_burst` des Gebäudes und reiht in
`sim/world/techno_ai/building_missions.rs` direkt
`CallFollowUp::BuildingFireAt` ein; der erste Schuss und der Standard `true`
nehmen den bestehenden `arm_delayed_fire`-Pfad.

## Gebäude-Wegpunkte

```ini
[General]                       ; rulesmd.ini
BuildingWaypoints=false         ; Boolean, Standard false
```

Das originale `CanUseWaypoint` eines Gebäudetyps liefert false. Mit diesem
Schlüssel können Gebäude im Planungsmodus ausgewählt werden und normale
Angriffsknoten behalten. Nur ein Angriffsbefehl wird ausgeführt, passend zum
Display-Klick-Hook von Phobos bei `0x4AE95E`: Ein geplanter Move-, Area-Guard-
oder anderer Nicht-Angriffsbefehl wird abgelehnt, statt für ein Gebäude
eingereiht zu werden, das ihn nicht ausführen kann. `0x4AE95E` überspringt bei
aktiver Planung den Rest des Klick-Handlers für jede Nicht-Angriffsaktion.

VERA prüft in `planning_selection_refusal` den Phobos-Schalter und
`rules.general.building_waypoints`, übergibt denselben Wert an
`ObjectType::can_use_waypoint` und lehnt in `planning_append` einen Datensatz
ab, der für eine Struktur kein `MegaMissionOrder::Attack` ist. Der Schlüssel
wird über `phobos_read` gelesen und schaltet Phobos allein ein.

## Klonen bei niedrigem Strom

```ini
[BuildingType]                  ; rulesmd.ini
Cloning=yes
Cloning.Powered=true            ; Boolean, Standard true
```

Ares 2.0 ließ eine `Cloning=yes`-Quelle `IsPowerOnline` prüfen; das
Originalspiel klonte auch bei Strommangel weiter.
`Cloning.Powered=false` stellt das ursprüngliche Verhalten wieder her. Es
entfernt nur die Strom-/Betriebsprüfung: Die Quelle muss weiterhin leben,
positive Gesundheit haben, darf nicht im Limbo sein und darf nicht gerade
weggewarpt werden. `true` behält die Ares-Prüfung. Ohne Ares prüfte die
originale Klonschleife nie Strom, dort ist der Schlüssel also ohne sichtbare
Wirkung.

Phobos liest den Schlüssel an `BuildingTypeExt` und verwendet ihn in
`BuildingExt::KickOutClone`. VERA liest `Cloning.Powered` an einem
`ObjectCategory::Building` über `phobos_read` und wendet ihn in
`kick_out_ares_clones` an: ohne Flag bleiben nur die Lebendig-/Positiv-
Gesundheits-/Limbo-/Warp-Prüfungen; mit Flag muss zusätzlich
`building_operational_state` true sein.

## Zuständigkeiten in VERA20K

- `rules/art_data.rs` besitzt `is_anim_delayed_burst`, Standard `true`.
- `rules/object_type.rs` besitzt `cloning_powered`, Standard `true`; der Leser
  liest den Schlüssel nur an einem Gebäudetyp.
- `rules/ruleset/general.rs` besitzt `building_waypoints`, Standard `false`.
- `rules/ruleset/config_hash.rs` nennt jede nicht standardmäßige Wahl im
  Mehrspieler-Regel-Digest; Originaldaten fügen kein Tag hinzu.
