---
layout: default
title: "Waffenkampf-Schlüssel"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Waffenkampf-Schlüssel

Diese Phobos-Schlüssel passen die Waffe und ihre Fehlerpfade an: die zufällige
Nachladeverzögerung, den Ringradius des Ufo-Lasers, die Stränge und die
Unterteilungstiefe des Elektrobogens sowie eine eigene Sprengkopf- und
Zielregel für `AmbientDamage=`. Jeder Schlüssel schaltet Phobos für sich ein;
bei `[General] Phobos=no` bleiben alle beim ursprünglichen Wert.

## Zufällige Nachladeverzögerung

```ini
[CombatDamage]
ROF.RandomDelay=0,2             ; Ganzzahl oder low,high-Bereich in Spielbildern, Standard 0,2
[Weapon]
ROF.RandomDelay=                ; ebenso; ungesetzt erbt [CombatDamage]
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[CombatDamage] ROF.RandomDelay` | `0,2` | Bereich der zufälligen Bilder, die nach dem Nachladen auf `ROF=` aufgeschlagen werden |
| `[Weapon] ROF.RandomDelay` | erbt | Derselbe Bereich für diese Waffe; `none` löscht ihn |

Das originale `TechnoClass_RearmDelay` zieht bei `0x006FD0B0` `RandomRanged(0, 2)`
für die Nachladeabweichung. Der Phobos-Hook `TechnoClass_RearmDelay_ROF` bei
`0x006FD0B5` behält diesen Zug und ersetzt sein Ergebnis durch
`GetRangedRandomOrSingleValue(ROF.RandomDelay)`: ein Einzelwert (oder ein
Bereich, dessen low nicht unter high liegt) wird direkt verwendet, ein
`low,high`-Bereich zieht ein weiteres `RandomRanged(low, high)` — der Standard
`0,2` verbraucht daher zwei Züge. Die `RandomRanged(3, 5)` im Feuerstoß sowie
die Veteranen-, Insassen- und Bunkerfaktoren bleiben unverändert.

## Schießen nach dem Legen von C4

Mit eingeschaltetem Phobos kann Infanterie mit C4 als Sekundärwaffe, etwa Tanya
und der Navy SEAL, nach dem Legen einer Ladung sofort schießen. Das Original
behandelt das Legen wie einen Schuss innerhalb eines Feuerstoßes dieser Waffe
und lässt sie `RandomRanged(3, 5)` Bilder warten. Der Phobos-Hook
`TechnoClass_RearmDelay_BurstDelays` bei `0x006FD05E` gibt einem noch nicht
begonnenen Feuerstoß keine Verzögerung und zieht keine Zufallszahl. Ein bereits
begonnener Feuerstoß und Infanterie ohne Sekundärwaffe, etwa das Psi-Kommando,
bleiben unverändert. Dafür gibt es keinen Schlüssel.

## Radius des Ufo-Lasers

```ini
[Weapon]
DiskLaser.Radius=240            ; Gleitkommazahl (Leptons), Standard 240
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[Weapon] DiskLaser.Radius` | `240` | Radius des Rings, den der aufladende Ufo-Laser um das Ufo zieht |

Das originale `DiskLaserClass` läuft eine 16-Punkt-Tabelle `RING` mit Radius 240
ab. Der Phobos-Hook `DiskLaser_Circle` bei `0x4A757B` multipliziert stattdessen
die 16 Einträge aus `Cos16Sects`/`Sin16Sects` mit dem Waffenradius und
schneidet gegen null ab; der Originalwert `240.0` behält die ursprüngliche
`RING`-Tabelle. Der Ring liefert nur die Linienendpunkte und Klangpositionen des
Ladestrahl; der Schaden bleibt unberührt.

## Elektrobogen-Stränge und -Tiefe

```ini
[Weapon]
Bolt.Disable1=no                ; boolesch, Standard no (äußerer Strang 1)
Bolt.Disable2=no                ; boolesch, Standard no (äußerer Strang 2)
Bolt.Disable3=no                ; boolesch, Standard no (Mittelstrang)
Bolt.Arcs=8                     ; Ganzzahl, Standard 8
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[Weapon] Bolt.Disable1` | `no` | Ersten äußeren Strang nicht zeichnen |
| `[Weapon] Bolt.Disable2` | `no` | Zweiten äußeren Strang nicht zeichnen |
| `[Weapon] Bolt.Disable3` | `no` | Mittelstrang nicht zeichnen |
| `[Weapon] Bolt.Arcs` | `8` | Unterteilungstiefe der Stränge |

`EBolt::Draw` zeichnet die beiden äußeren Stränge und den Mittelstrang aus einem
Zufallslauf und teilt ein Stück länger als 64, solange die Stapeltiefe unter 8
liegt (`0x4C20BC`). Phobos' `EBoltExt` kopiert `Bolt.Disable1..3` und
`Bolt.Arcs` beim Erzeugen auf jeden Bogen (`Ext/EBolt/Body.cpp`), überspringt
die Ausgabe eines gesperrten Strangs bei `0x4C24C3`, `0x4C25D0` und `0x4C26D5`
(außen 1, außen 2, Mitte) und ersetzt den Tiefenvergleich bei `0x4C20BC` durch
`Bolt.Arcs`. `Bolt.Arcs=0` zeichnet jeden Strang als ein gerades Stück und
verbraucht keinen Unterteilungszug. Die Farben aus `Bolt.Color*` gelten
weiterhin für die verbliebenen Stränge.

## Sprengkopf und Ziel des Ambient-Damage

```ini
[General]
AmbientDamage.IgnoreTarget=false ; boolesch, Standard false
[Weapon]
AmbientDamage.Warhead=           ; WarheadType; ungesetzt erbt Warhead=
AmbientDamage.IgnoreTarget=      ; boolesch; ungesetzt erbt [General]
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] AmbientDamage.IgnoreTarget` | `false` | Ob `AmbientDamage=` der Waffe das eigene Ziel überspringt |
| `[Weapon] AmbientDamage.Warhead` | erbt `Warhead=` | Sprengkopf für den Ambient-Schaden der Waffe; `none` löscht ihn |
| `[Weapon] AmbientDamage.IgnoreTarget` | erbt `[General]` | Überschreibung je Waffe |

Ambient-Schaden sind die Sekundärtreffer der Railgun-Linie
(`TechnoClass::FireAt`, Arm `IsRailgun`, `0x0070C690`) und der Zellendurchlauf
der Schallwelle (`WaveClass::DamageArea`, `0x0075F330`). Phobos' Hook
`AmbientDamage_Warhead` ersetzt den bei `0x70CBDA` geladenen `Warhead=`, und
`WaveClass_DamageArea_AmbientDamageWarhead` ersetzt die Ladung bei `0x75F39D`
(Welle, wo derselbe Wert auch Mauern prüft). Sein `Nullable<WarheadTypeClass*>::Read` nutzt `Find`, nicht `FindOrAllocate`: Ein Name ohne geladenen Sprengkopf lässt das Lesen scheitern, die Nullable bleibt ungesetzt und die Waffe behält ihren eigenen `Warhead=`.

Mit `AmbientDamage.IgnoreTarget=yes` überspringt der Railgun-Hook
`TechnoClass_Railgun_AmbientDamageIgnoreTarget1` bei `0x70C862` einen Empfänger
gleich dem Ziel der Waffe vor der Entfernungsprüfung und vor der Trefferliste,
`...IgnoreTarget2` bei `0x70CA8B` überspringt den Nachtrag für ein von der Linie
nie getroffenes Ziel; `WaveClass_DamageArea_AmbientDamageIgnoreTarget` bei
`0x75F415` überspringt das `ReceiveDamage` des Ziels. Der normale Kugelschaden
der Waffe bleibt unberührt.

## Wo VERA20K es besitzt

- `rules/weapon_type.rs`, `rules/ruleset/general.rs` und
  `rules/phobos_globals.rs`: die Schlüssel, mit den Phobos-Lesern gelesen,
  sodass jeder einzelne Phobos einschaltet; bei ausgeschaltetem
  `RuleSet::phobos()` liefern die Zugriffe die Originalwerte.
- `sim/combat/rof.rs`: `get_rof` verbraucht den Originalzug und nutzt dann den
  Einzelwert oder ein `RandomRanged(low, high)`; `sim/combat/world_fire.rs`
  reicht den aufgelösten Bereich nur bei aktivem Phobos durch.
- `sim/world/disk_laser.rs`: `disk_laser_ring` und `tick_disk_lasers`.
- `sim/combat/electric_bolt.rs`, `app/presentation/electric_bolts.rs` und
  `render/electric_bolt.rs`: die Geburt trägt Strangmaske und Tiefengrenze.
- `sim/combat/railgun.rs` und `sim/world/sim_combat_commit.rs` (Wellenempfänger):
  Ambient-Sprengkopf und Zielübersprungsung.
- `rules/ruleset/config_hash.rs`: `phobos-rof-random-delay-v1`,
  `phobos-weapon-combat-settings-v1` und
  `phobos-ambient-damage-ignore-target-v1` gehen nur bei aktivem Phobos und
  abweichendem Wert in den Mehrspieler-Regelhash ein.

## Abweichungen

- Phobos zwischenspeichert den letzten Ufo-Radius und seine 16 `DrawCoords` in
  Klassenvariablen und baut den Ring nur bei geändertem Radius neu; die Rückkehr
  auf `240.0` nach einem eigenen Radius lässt Index 15 bei -53 statt der
  ursprünglichen -54 (ein Pixel). VERA20K baut den Ring je Schuss neu und
  erreicht die Originaltabelle nur exakt bei `240.0`; die Abweichung betrifft
  einen Ringsegment-Endpunkt um ein Pixel.
- Phobos schreibt `Bolt.Arcs` direkt in den Tiefenvergleich, während der Stapel
  der wartenden Stücke 8 Einträge hat; Werte über 8 laufen im Original über den
  Stapel hinaus. VERA20K begrenzt die Unterteilungstiefe auf 8.
- Phobos entscheidet anhand des Werts beim Lesen jeder INI-Ebene; VERA20K liest die zusammengeführte INI. Nennt eine frühere Ebene einen gültigen Sprengkopf und überschreibt eine spätere den Namen mit einem fehlenden, fällt VERA20K auf `Warhead=` zurück, während Phobos den zuvor aufgelösten Zeiger behält.