---
layout: default
title: "MultiWeapon und Angriffsstimmen je Waffe"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# MultiWeapon und Angriffsstimmen je Waffe

Diese TechnoType-Schlüssel erlauben mehr als zwei Waffen und einer gewählten
Waffenslot eine eigene Angriffsstimme. Sie gehören zur Phobos-Erweiterung: Ist
`[General] Phobos=` nicht gesetzt (Automatik), aktivieren diese Schlüssel in den
Regeln Phobos von selbst; mit ausdrücklichem `[General] Phobos=no` oder dem
Launcher-Schalter Aus bleibt der Original-Lader aktiv und die Schlüssel werden
nicht gelesen.

```ini
[TechnoType]
MultiWeapon=yes                  ; Boolean, Standard no
MultiWeapon.SelectCount=3        ; Integer, Standard 2; nur bei MultiWeapon=yes gelesen
MultiWeapon.IsSecondary=1,2      ; nullbasierte Waffenindizes, Standard leer; nur bei MultiWeapon=yes und WeaponCount > 0 gelesen
VoiceWeaponNAttack=              ; Sound-Eintrag, N ab 1
VoiceEliteWeaponNAttack=         ; fehlt: erbt beim Anlegen des Slots VoiceWeaponNAttack
VoiceIFVRepair=                  ; Sound-Eintrag: Reparaturwaffen-Angriffsstimme für jeden TechnoType
```

`MultiWeapon.SelectCount` und `MultiWeapon.IsSecondary` hängen von
`MultiWeapon=yes` ab. `MultiWeapon=no` leert die Sekundärindexliste, behält aber den
bisherigen Wert von `MultiWeapon.SelectCount`. `MultiWeapon.IsSecondary` wird nur
bei `WeaponCount > 0` gelesen; eine nicht leere Liste führt ihre gültigen Slotindizes
mit den vorhandenen Sekundärindizes zusammen und kürzt sie auf den aktuellen
`WeaponCount`. Die nummerierten Stimmenschlüssel werden gelesen, wenn der Typ
nummerierte Waffen liest (`TurretCount > 0` oder `MultiWeapon=yes`) und
`WeaponCount > 0`. Ihr Zustand folgt Phobos' `ParseVoiceWeaponAttacks` je
Regeldurchgang: Er wird geleert, wenn das nummerierte Lesen aus ist, auf
`WeaponCount` gekürzt, ein fehlender Schlüssel einer späteren Regel-Ebene behält
den bisherigen Slotwert, und nur ein neu angelegter Slot erbt die aktuelle normale
Stimme in den Elite-Slot. Ausdrückliches `none` oder `<none>` speichert keine Stimme
und unterdrückt die Vererbung der normalen nummerierten Stimme; danach geht die
Auswahl zur Primär-/Sekundär-Überschreibung und zur `VoiceAttack`-Liste weiter.

## MultiWeapon-System

`MultiWeapon=yes` lässt den Typ `Weapon1..WeaponCount` (und passende
`EliteWeaponN`) statt `Primary`/`Secondary` lesen, ohne Turm. Der Phobos-Hook bei
`0x7128B2` schickt auch Typen mit `TurretCount > 0` durch den nummerierten Pfad,
sodass ein Fahrzeug mit Turm ohne `Gunner=yes` die zusätzlichen Slots nutzen kann.

Die Auswahl folgt `SelectMultiWeapon` (`0x6F3428`): Die Kandidatenzahl ist
`min(WeaponCount, MultiWeapon.SelectCount)`. Weniger als 2 Kandidaten liefern
direkt Slot 0; genau 2 fallen auf die ursprüngliche Auswahlleiter zurück; ab 3
beginnt die MultiWeapon-Auswahl: Zuerst werden sekundäre Kandidaten geprüft
(laut `MultiWeapon.IsSecondary`, sonst Slots ab 1) mit Vorrang für Flugabwehr-,
U-Bootabwehr-, Absaug- und Elektroangriffswaffen, danach werden die übrigen Slots
ab 0 auf die erste feuerfähige Waffe geprüft. Waffen außerhalb von `SelectCount`
bleiben über explizite Waffenindex-Pfade (`ForceWeapon`, `DeployFireWeapon`)
erreichbar; Wachreichweite (`GetMultiWeaponRange`) und Threat-Bits decken die
aktiven auswählbaren Slots ab.

`MultiWeapon.IsSecondary` ist eine nullbasierte Waffenindexliste. Ohne sie gilt die
Phobos-Quellregel `IsSecondary(index) = index != 0` (Slot 0 primär, ab Slot 1
sekundär); Gattling-Typen behandeln ungerade Nicht-Null-Slots als sekundär.
Gattling-Typen und `TurretCount > 0 && Gunner=yes` behalten die ursprüngliche
Auswahl.

## Angriffsstimmen je Waffe

Bei aktiven nummerierten Waffen und `WeaponCount > 0` liest der Typ je Slot
`VoiceWeaponNAttack` und `VoiceEliteWeaponNAttack`. Hook `0x7090A0` (Phobos
`GetVoiceAttack`) behandelt zuerst Reparaturwaffen (`Damage < 0`): `VoiceIFVRepair=`
eines beliebigen TechnoTyps hat Vorrang; fehlt es oder steht `none`/`<none>`, fällt
nur ein exakt großgeschriebener `FV`-Typ auf das globale `[AudioVisual] VoiceIFVRepair=`
zurück. Danach kommen die nummerierte Stimme des gewählten Slots, die über
`IsSecondary` gewählte Primär-/Sekundär-Überschreibung (eine fehlende
Elite-Überschreibung fällt auf ihre normale Überschreibung zurück) und zuletzt die
zufällige `VoiceAttack`-Liste. Eine fehlende oder unbekannte Elite-Stimme erbt beim
Anlegen des Slots die normale Stimme; ausdrückliches `none` oder `<none>`
unterdrückt die nummerierte Elite-Stimme ohne Vererbung der normalen, danach folgen
die Primär-/Sekundär-Überschreibung und die `VoiceAttack`-Liste. Der Zustand bleibt
je Regeldurchgang erhalten: `VoiceIFVRepair=` behält bei fehlendem, leeren oder
unbekanntem Namen den Wert der früheren Ebene und löscht ihn bei `none`/`<none>`;
auch jeder nummerierte Stimmenslot behält beim Fehlen des Schlüssels in einer
späteren Karte oder einem Modus den Wert der früheren Ebene. Bei gleichzeitig
aktivem Ares behält der Typ-Schlüssel `VoiceRepair=` von Ares die höchste Priorität,
danach folgt Phobos `VoiceIFVRepair=`; ein fehlendes Ares `VoiceRepair=` läuft
weiter durch die obige Leiter.

## Zuständigkeit in VERA20K

- `rules/native_processing/pass_techno.rs` — `ReadMultiWeapon` und der
  `ParseVoiceWeaponAttacks`-Slotzustand je Durchgang.
- `rules/object_type`, `rules/ruleset/loading.rs` — installierte nummerierte
  Stimmen, `IsSecondary`-Klassifikation, Primär-/Sekundär-Überschreibungen und
  die Sound-Namentabelle.
- `sim/combat/combat_weapon.rs` und `sim/combat/threat_range.rs` — MultiWeapon-
  Auswahl, Durchschnittsschaden, Threat-Bits und Wachreichweite.
- `sim/world/selection_voice.rs` — nummerierte Stimme, Überschreibungs-Rückfall
  und Priorität der `VoiceAttack`-Liste.