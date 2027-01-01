---
layout: default
title: "MultiWeapon, Waffenstimmen und Warp-Waffen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# MultiWeapon, Waffenstimmen und Warp-Waffen

Diese TechnoType-Schlüssel erlauben mehr als zwei Waffen, eine Angriffsstimme je
Waffe und eine Waffe am Teleportziel während des Warps. Sie gehören zur
Phobos-Erweiterung: Ist `[General] Phobos=` nicht gesetzt (Automatik),
aktivieren diese Schlüssel in den Regeln Phobos von selbst; mit ausdrücklichem `[General] Phobos=no` oder dem
Launcher-Schalter Aus bleibt der Original-Lader aktiv, die Schlüssel werden
nicht gelesen und die Warp-Waffenfelder bei der Regelverarbeitung geleert.

```ini
[TechnoType]
MultiWeapon=yes                  ; Boolean, Standard no
MultiWeapon.SelectCount=3        ; Integer, Standard 2; nur bei MultiWeapon=yes gelesen
MultiWeapon.IsSecondary=1,2      ; nullbasierte Waffenindizes, Standard leer; nur bei MultiWeapon=yes gelesen
VoiceWeaponNAttack=               ; Sound-Eintrag, N ab 1
VoiceEliteWeaponNAttack=          ; fehlt: erbt beim Anlegen des Slots VoiceWeaponNAttack
VoiceIFVRepair=                   ; Reparaturstimme je Typ; FV fällt auf [General] zurück
WarpInWeapon=                     ; Waffe
WarpInMinRangeWeapon=             ; Standard WarpInWeapon
WarpInWeapon.UseDistanceAsDamage=no
WarpOutWeapon=                    ; Waffe
ForceWeapon.Buildings=0           ; erzwungener Waffenindex; -1 ungesetzt (gleiches Prinzip)
ForceWeapon.Cloaked=2             ; Tarnzustand des Ziels
ForceWeapon.Disguised=            ; Tarnungszustand des Ziels
ForceWeapon.UnderEMP=             ; EMP-Zustand des Ziels
ForceWeapon.Naval.Decloaked=      ; enttarnte tarnfähige Marineeinheit
ForceWeapon.Infantry=             ; Zielkategorie; Naval.Units, Units, Aircraft entsprechend
ForceAAWeapon.Infantry=           ; Luftüberschreibung für ForceWeapon.Infantry
ForceAAWeapon.Units=              ; Luftüberschreibung für ForceWeapon.Units
ForceAAWeapon.Aircraft=           ; Luftüberschreibung für ForceWeapon.Aircraft
ForceWeapon.InRange=              ; Ganzzahlliste, -1 ist Stoppmarke
ForceWeapon.InRange.Overrides=    ; Gleitkommaliste, Zellen; <=0 ohne Überschreibung
ForceWeapon.InRange.TechnoOnly=   ; [General], Standard yes
ForceWeapon.InRange.ApplyRangeModifiers= ; [General], Standard no
ForceAAWeapon.InRange=            ; Luftziele prüfen dies vor ForceWeapon.InRange
ForceAAWeapon.InRange.Overrides=
ForceAAWeapon.InRange.ApplyRangeModifiers=
NoSecondaryWeaponFallback=no      ; kein Rückfall von Primär- auf Sekundärwaffe
NoSecondaryWeaponFallback.AllowAA=no ; Rückfall für AA-Projektile erlauben
AllowWeaponSelectAgainstWalls=    ; nullbarer Boolean, Standard [CombatDamage]
NoAmmoWeapons=                    ; Ganzzahlliste von Waffenindizes, Standard leer
NoAmmoWeapons.IgnoreNeverUse=yes  ; Boolean, Standard yes
NoAmmoAmount=0                    ; Integer, Schwelle für niedrige Munition
NoAmmoWeapon=-1                   ; Rückfall-Waffenindex, Standard -1
VeteranRange=                     ; nullbarer Float, Standard [General]

[CombatDamage]
AllowWeaponSelectAgainstWalls=no  ; globaler Standard no

[General]
VeteranRange=1.0                  ; globaler Standard 1.0
```

`MultiWeapon.SelectCount` und `MultiWeapon.IsSecondary` hängen von
`MultiWeapon=yes` ab. Die Stimmenschlüssel werden gelesen, wenn `ReadMultiWeapon`
aktiv ist (`TurretCount > 0` oder `MultiWeapon=yes`) und `WeaponCount > 0`;
`VoiceIFVRepair` wird für jeden Typ gelesen und aktiviert Phobos für sich allein.
Der Stimmzustand folgt Phobos' `ParseVoiceWeaponAttacks` je Durchlauf: er wird
geleert, wenn `ReadMultiWeapon` aus ist, auf `WeaponCount` gekürzt, ein fehlender
Schlüssel behält den Wert des vorherigen Durchlaufs, und nur ein neu angelegter
Slot erbt die normale Stimme dieses Durchlaufs in die Elite-Stimme (eine
bestehende Elite-Stimme bleibt erhalten).

## MultiWeapon

`MultiWeapon=yes` liest `Weapon1..WeaponCount` (und `EliteWeaponN`) statt
`Primary`/`Secondary`, auch ohne Turm. Der Phobos-Hook bei `0x7128B2` nutzt den
nummerierten Pfad ebenfalls für `TurretCount > 0`, sodass auch ein Typ mit Turm
und `Gunner=no` zusätzliche Slots verwenden kann.

Die Auswahl folgt `SelectMultiWeapon` (`0x6F3428`): höchstens
`min(WeaponCount, MultiWeapon.SelectCount)` Kandidaten. Bei weniger als 2 wird
direkt Slot 0 geliefert; bei genau 2 greift die Originalleiter, außer
`NoSecondaryWeaponFallback=yes`; ab 3 prüft die MultiWeapon-Auswahl zuerst
sekundäre Kandidaten (Indexliste aus `MultiWeapon.IsSecondary`, sonst Slots ab
1), bevorzugt dabei Waffen mit Luftabwehr-/U-Boot-/Absaug-/Elektro-Priorität
über `MultiWeaponCanFire` und merkt sich die übrigen; danach werden die
restlichen Slots ab 0 auf die erste feuerfähige Waffe geprüft.
`NeverUse=yes`, falsche Luftabwehr, `Verses=0` und unzulässige Sonderziele
werden übersprungen; ist keine Waffe nutzbar, antwortet Slot 0. Waffen außerhalb
von `SelectCount` bleiben über explizite Waffenindex-Pfade (wie
`DeployFireWeapon`) erreichbar; der Wachbereich (`GetMultiWeaponRange`) deckt die
wählbaren Slots und die Bedrohungsbits alle aktiven Slots ab.

`0x6F3428` führt vor den Originalzweigen Phobos' `SelectForceWeapon`
(`Ext/TechnoType/Body.cpp:66`) und danach `SelectMultiWeapon` aus.
`ForceWeapon*` liefert den ersten nichtnegativen Waffenindex in dieser
Reihenfolge: Zielzustandsschlüssel (`Naval.Decloaked`, `Cloaked`, `Disguised`,
`UnderEMP`), `ForceWeapon.InRange` / `ForceAAWeapon.InRange` (bei Luftzielen
zuerst die AA-Liste, mit `TechnoOnly`-Prüfung), dann Zielkategorie-Schlüssel
(`Buildings`/`Defenses` getrennt über `BuildCat=Combat`,
`Infantry`/`Units`/`Aircraft` samt `ForceAAWeapon`-Luftüberschreibungen,
`Naval.Units` für Marineziele). InRange-Einträge laufen der Reihe nach:
positive Einträge nutzen die Zellendistanz aus `Overrides` oder bei
`ApplyRangeModifiers=yes` die Waffenreichweite mit Modifikatoren; ein negativer
Eintrag beendet die Prüfung ohne Erzwingen, sobald die aktuelle Distanz in der
wirksamen Reichweite liegt. In VERA nutzt `ApplyRangeModifiers`
`range_with_modifiers` (Basis-Upgrades, `VeteranRange`/`RANGE`, AttachEffects,
WASM-Module und Transporter-Reichweitenquellen). Ohne Überschreibung und mit
`ApplyRangeModifiers=no` bleibt die Reichweite laut Phobos-Referenzquelle 0.

Phobos' `GetWeaponIndexAgainstWall` (`Ext/Techno/WeaponHelpers.cpp:198..230`)
läuft über den Hook `0x6F33CD` vor OpenTransportWeapon; dieselbe Wandwaffenwahl
nutzen der WhatAction-Wandcursor (`0x70095A`), die Zellen-Eintrittsprüfungen
von Infanterie und Fahrzeugen (`0x51C1F1` / `0x73F495`) und die
Bedrohungsbewertung (`0x6F8C9D`, `0x6F8CE3`, `0x6F8DD2`). Bei einem Zellziel
wählt es Slot 1, wenn eine Sekundärwaffe existiert, die Primärwaffe nicht
`SkipWeaponPicking` hat, die Zelle für die Primärwaffe unzulässig ist oder deren
`AttachEffect.CheckOnFirer` beim Schützen scheitert und `NoSecondaryWeaponFallback`
aus ist oder `CanFireNoAmmoWeapon(this, 1)` gilt. Bei einem intakten Wand-Overlay
behalten Typen mit nicht-Gattling-Turm, fehlende Wände oder
`AllowWeaponSelectAgainstWalls=no` (der Typwert überschreibt die
`[CombatDamage]`-Globalangabe) die aktuelle Waffe. Andernfalls wird die
Sekundärwaffe gewählt, wenn die Primärwaffe diese Wand nicht treffen kann
(`Wall`, oder `Wood` auf einer Holzwand), `CanFireNoAmmoWeapon(this, 1)` gilt
oder die Primärwaffe durch ihre AttachEffect-Bedingung verboten ist, die
Sekundärwaffe die Wand treffen kann und nicht verboten ist und entweder
`NoSecondaryWeaponFallback` aus ist oder die Primärwaffe durch AttachEffect
verboten ist; sonst bleibt die aktuelle Waffe.

`NoAmmoWeapons` ist der Hook `0x6F3415` nach OpenTransportWeapon und vor den
Original-Slots (unter Phobos ersetzt er Ares' `0x6F3410`-Hook). Wenn `Ammo >= 0`
des Typs gilt und die aktuelle Munition des Objekts höchstens `NoAmmoAmount`
beträgt, werden die aufgeführten Indizes der Reihe nach über
`MultiWeaponCanFire` geprüft und der erste feuerfähige Index gewinnt; kann
keiner feuern und ist `NoAmmoWeapon >= 0`, wird dieser Index geliefert; sonst
läuft die Originalleiter weiter. `NoAmmoAmount` und `NoAmmoWeapon` werden mit
Ares geteilt und bei aktivem Phobos in Phobos' eigenen Zustand gelesen.

`VeteranRange` wird von `GetRangeWithModifiers` (`Ext/WeaponType/Body.cpp:424..468`)
bei aktivem Phobos und der Rangfähigkeit `RANGE` des Schützen angewandt: Ein
Veteran braucht `RANGE` in `VeteranAbilities`, ein Elite in `VeteranAbilities`
oder `EliteAbilities`, ein Rekrut erhält sie nie. Der Typwert `VeteranRange`
überschreibt `[General] VeteranRange` (Standard `1.0`); der Multiplikator ist
nach unten auf 0 begrenzt. VERAs Reihenfolge ist: OpenTopped-Reichweitenquelle,
Basis-Upgrades, `VeteranRange`-Multiplikator, dann AttachEffects, WASM-Module
und Transporter-Reichweitenquellen, mit Endwert nicht unter 0.

`NoSecondaryWeaponFallback=yes` verhindert im Original-`PickWeaponIndex`-Hook
(`0x6F36DB`), dass bei feuerfähiger Primärwaffe auf die Sekundärwaffe
zurückgefallen wird. `NoSecondaryWeaponFallback.AllowAA=yes` erlaubt diesen
Rückfall weiterhin bei Luftzielen, deren Sekundärprojektil `AA=yes` hat (samt
bestehender Ausnahme für Waffen ohne Munition). In `SelectMultiWeapon` schaltet
`AllowAA=yes` bei Luftzielen die Sekundär-zuerst-Suche ab und prüft ab Slot 0
der Reihe nach (die Sekundärwaffe wird weiterhin versucht, wenn Slot 0 nicht
feuern kann).

`MultiWeapon.IsSecondary` ist eine nullbasierte Indexliste. Eine nicht leere
Liste in einer Regel-Ebene passt die Slot-Flags auf die aktuelle `WeaponCount` an,
behält bereits gesetzte Flags innerhalb dieser Länge, ignoriert Indizes außerhalb
des Bereichs und setzt die aufgeführten; `MultiWeapon=no` löscht alle Flags. Ohne
Liste gilt wie im Phobos-Quelltext `IsSecondary(index) = index != 0` (Slot 0
primär, ab 1 sekundär); Gattling-Typen und `TurretCount > 0 && Gunner=yes` behalten
die Originalauswahl.

Die Laufzeitprüfungen von Phobos `MultiWeaponCanFire` sind an die
Auswahl-Einstiegspunkte angebunden: Für Waffen ohne `SkipWeaponPicking` werden
Gelände-/Kategoriezulässigkeit, `CanTargetHouses`, `MinHealth`/`MaxHealth` und
AttachEffects geprüft; bei lebenden Zielen zusätzlich angeheftete Bomben und
Entschärfer, Temporal-Warp-Out sowie Parasit-/Mind-Control-/Absaugzustände. Bei
ausgebauten Gebäuden sowie Gebäuden mit `CanOccupyFire=yes` bleiben Bedrohungsbits
und Durchschnittsschaden auf dem nativen Slot-0/1-Pfad.

## Angriffsstimmen je Waffe

Bei aktivem `ReadMultiWeapon` (Turm oder `MultiWeapon=yes`) und vorhandenen Waffen
liest der Typ pro Slot `VoiceWeaponNAttack` und `VoiceEliteWeaponNAttack`. Der
Hook `0x7090A0` versucht zuerst die Reparaturstimme, dann die Waffenstimme, dann
die über `IsSecondary` gewählte Primär-/Sekundärstimme und zuletzt die zufällige
`VoiceAttack`-Liste. Eine fehlende Elite-Stimme erbt beim Anlegen des Slots die
normale; ein explizites `none` oder `<none>` unterdrückt die Elite-Stimme ohne
Rückfall auf die normale. Unter Phobos nutzt die Reparaturstimme die
`VoiceIFVRepair` des Typs, für `FV` ohne eigene Angabe `[General] VoiceIFVRepair`;
Ares' `VoiceRepair` wird nicht herangezogen.

## WarpIn- und WarpOut-Waffen

Die normale Teleport-Locomotion (`process_teleport_locomotor`) detoniert
`WarpOutWeapon` am Abflugort direkt nach der WarpOut-Animation. Danach wird die
überquerte Strecke gemessen; nach der WarpIn-Animation detoniert `WarpInWeapon`
oder bei einer Strecke (Leptonen) unter `ChronoRangeMinimum` `WarpInMinRangeWeapon`.
`WarpInWeapon.UseDistanceAsDamage=yes` ersetzt den Schaden der gewählten
WarpIn-Waffe durch die ganzen überquerten Zellen (Strecke geteilt durch Leptonen
pro Zelle). Beide Waffen richten sich mit dem Teleporter als Auslöser auf ihn
selbst; auch bei der Standardeinstellung `AllowDamageOnSelf=no` werden
zielbezogene Effekte wie `AttachEffect` auf den Teleporter angewendet, nur der
Schaden entfällt. `WarpInWeapon.FireAsSelf` und `WarpOutWeapon.FireAsSelf` wurden
in Phobos DevBuild #28 entfernt und werden nicht gelesen. Chronosphären-Warps
bleiben unverändert.

## Umsetzung in VERA20K

- `rules/object_type`, `rules/native_processing/pass_techno.rs`: Schlüssel,
  Slots, `IsSecondary`, `ForceWeapon*`/`NoSecondaryWeaponFallback`,
  `AllowWeaponSelectAgainstWalls`, `NoAmmoWeapons*`, `VeteranRange`, Stimmen,
  Warp-Referenzen und Digest.
- `sim/combat/combat_weapon.rs`, `fire_error.rs`, `greatest_threat.rs`,
  `threat_range.rs`: Auswahl, erzwungene Waffen, `PickWeaponIndex`, Wandwaffen,
  `NoAmmoWeapons` und `NoAmmoWeapon`, Schadensmittel, Bedrohungsbits und
  Wachbereich.
- `sim/attach_effect_state.rs`: `range_with_modifiers` und der
  `VeteranRange`-Multiplikator für die Rangfähigkeit `RANGE`.
- `sim/combat/phobos_multiweapon.rs`: Laufzeit-Reichweiten- und
  AttachEffects-Prüfungen für `MultiWeaponCanFire` und erzwungene Waffen.
- `sim/world/object_entry.rs`, `sim/world/move_cell_input.rs`,
  `sim/movement/path_batch.rs`: weltraumabhängige Waffenauswahl für
  Geländeobjekte, Wandcursor-Prüfung und Umgehung des Batch-Caches.
- `sim/world/selection_voice.rs`: Reihenfolge der Waffenstimmen.
- `sim/world/object_turn.rs`: Detonationen der Warp-Waffen.
- `sim/world/sim_combat_commit.rs`: gemeinsamer Sofortdetonations-Helfer.

## Verbleibende Unterschiede

- Phobos `Ext/Techno/Hooks.Firing.cpp:110..117` übergibt `ignoreNeverUse` über
  einen Kommaausdruck, sodass das Flag den vierten Parameter von
  `MultiWeaponCanFire` nie erreicht. VERA übergibt
  `NoAmmoWeapons.IgnoreNeverUse` wie dokumentiert und wie es die Signatur
  erwartet; mit dem Standard `yes` stimmen beide überein, nur
  `IgnoreNeverUse=no` unterscheidet sich.