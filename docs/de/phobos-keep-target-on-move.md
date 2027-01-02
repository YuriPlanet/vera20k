---
layout: default
title: "Optionales Phobos-Zielbehalten beim Fahren"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-Zielbehalten beim Fahren

Diese Phobos-Funktion ist standardmäßig aus und wird nur von einem
`[VehicleType]` eingeschaltet. Erhält ein Fahrzeug einen gewöhnlichen
Move-Befehl, behält es sein bereits gehaltenes Angriffsziel, statt es zu
löschen, und prüft danach in jedem Zug erneut, ob das Ziel noch in Reichweite
der Waffe liegt, die es angreifen würde.

```ini
[VehicleType]                          ; rulesmd.ini oder die Typdaten der Karte
KeepTargetOnMove=yes
KeepTargetOnMove.Weapon=-1             ; GetWeapon-Slot, -1 wählt gegen das Ziel
KeepTargetOnMove.NoMorePursuit=yes     ; yes verwirft ein Ziel, das im Stand aus der Reichweite läuft
KeepTargetOnMove.ExtraDistance=0.0     ; Zellen auf die gemessene Reichweite; darf negativ sein
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `KeepTargetOnMove` | `false` | ein Move behält das TarCom, wenn das Ziel noch angreifbar ist |
| `.Weapon` | `-1` | Waffenslot der Prüfung pro Zug; `-1` wählt gegen das Ziel |
| `.NoMorePursuit` | `true` | `false` reiht Attack ein, wenn ein stehender Guard das Ziel sonst verwerfen würde |
| `.ExtraDistance` | `0` | Zellen auf die gemessene Waffenreichweite; negativ verkürzt sie |

Der Move-Haken behält das Ziel nur, wenn das Ereignis kein Zielobjekt trägt, der
Akteur eine Unit ist, ihr TarCom nicht leer ist und `IsCloseEnoughToAttack`
dieses TarCom mit der aktuell gewählten Waffe akzeptiert. Der Befehl schreibt
weiterhin das Ziel der Bewegung und reiht Move ein; nur das Löschen des Ziels
und das Kopieren des Ziels an offene Transportplätze werden übersprungen. Ob
die Unit während der Fahrt feuern kann, wird nie geprüft.

In jedem `UnitClass::AI` nach FootClass::AI fragt das Latch pro Unit erneut die
Reichweite der konfigurierten Waffe ab. Ein Ziel außerhalb dieser Reichweite
löscht TarCom und Latch. Steht die Unit auf Guard und ist `NoMorePursuit=no`,
wird stattdessen Attack eingereiht, damit sie die Verfolgung wieder aufnimmt.
Ein abgelaufenes Ziel oder ein Typ mit ausgeschaltetem Schlüssel löscht das
Latch. Eine Mission außerhalb von Move und Guard lässt es unverändert, wie
Phobos; der nächste MegaMission-Befehl einer Unit (außer AreaGuard) setzt es im
Nicht-Behalten-Zweig zurück, sofern der Befehl das Ziel nicht erneut behält.
Move und Guard behalten es nur, solange das Ziel erreichbar bleibt.

## Wo VERA20K es besitzt

- `rules/object_type.rs` und `rules/object_type/reader.rs`: die vier Felder von
  `TechnoTypeExt::KeepTargetOnMove`, in Phobos' Reihenfolge
  (`Body.cpp:1167-1170`) aus dem eigenen Abschnitt des Typs gelesen, über
  `phobos_read`: `read_bool`, `read_int`, `read_bool`,
  `read_phobos_leptons`. Der letzte rechnet Zellen über den nativen
  `ftol`-Weg in Leptons um.
- `rules/ruleset/config_hash.rs`: die Mehrspieler-Regelprüfsumme nennt die
  Typen, die `KeepTargetOnMove` setzen, mit den drei Einstellungen, die sein
  Ergebnis ändern. Weltstände ohne den Schlüssel ändern die Prüfsumme nicht.
- `sim/game_entity.rs` und `sim/game_entity/wire.rs`: das Latch pro Unit,
  Konstruktor false und `#[serde(default)]`. `sim/snapshot/migration.rs` führt
  das Feld als in jedem älteren Spielstand fehlend, wo es als
  Konstruktor-false gelesen wird.
- `sim/world/world_commands.rs`: der Move-Haken `0x004C7462`, vor dem nativen
  Target-Setter `0x004C7467` und dem Offene-Transportplätze-Teil bei
  `0x004C749D`. Ein Treffer schreibt das Bewegungsziel selbst und kehrt zurück,
  wie Phobos' Sprung nach `0x004C74C0`.
- `sim/world/keep_target_on_move.rs`: `UpdateKeepTargetOnMove`
  (`src/Ext/Unit/Body.cpp:106-158`) und sein `UnitClass::AI`-Aufruf
  `0x00736480`, nach `0x0073647B call 0x004DA530` (FootClass::AI) und vor dem
  zweiten Ready/Commence des Unit-Körpers.
- `sim/combat/in_range.rs`: `in_range_with_weapon` verwendet den gewöhnlichen
  Source/Target/InRange-Besitzer mit einem vom Aufrufer gewählten
  Waffeneintrag, sodass `ExtraDistance` die Prüfung erweitert, ohne die
  Reichweitenregeln zu duplizieren.

## Kompatibilitätshinweise

- Phobos addiert `ExtraDistance` direkt auf `Range` des `WeaponType`-Eintrags.
  VERA klont den Eintrag für die Prüfung und nutzt `saturating_add`, sodass ein
  übergroßer INI-Wert begrenzt statt in einen Sentinel zu laufen. Werte, die
  eine Karte sinnvoll nutzt, sind identisch.
- Der Anfangshaken nutzt VERA's `CanFireAtTarget`-Besitzer (`0x006F7780`,
  gewählte Waffe plus InRange, ohne Legalitätsprüfung). Es ist dieselbe Schranke,
  die Phobos über `IsCloseEnoughToAttack` erreicht, und sie fragt bewusst keine
  Feuer-while-moving-Fähigkeit ab.
- Ein `.Weapon` oberhalb der Slots der Unit findet keinen Eintrag und fragt
  keine Reichweite ab, wie Phobos' leerer `GetWeapon`-Zweig; das Latch bleibt.
