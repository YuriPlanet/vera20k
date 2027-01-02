---
layout: default
title: "Optionaler Phobos AttachEffect"
lang: de
---

# Optionaler Phobos AttachEffect

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Merkmal ist in jedem Build enthalten. Es registriert `[AttachEffectTypes]`, hängt diese Effekte von Sprengköpfen, Waffen und TechnoTypes an und liest die Werte, Waffen, Tönungen, Abwürfe und Blöcke für kritische Treffer jedes Effekts nur dann, wenn der Phobos-Schalter des Spiels an ist: `[VERA] Phobos=`, die Optionseinstellung, `[General] Phobos=` oder ein Phobos-eigener Schlüssel in den geladenen Regeln (siehe [Phobos](phobos.md)). Mit Retail-Daten ist der Schalter aus; ein Standardspiel hat keinen Anhängevektor, Instanzlebenszyklus oder Waffenauslöser und spielt wie `gamemd.exe`.

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; game frames; negative = indefinite
Duration.ApplyFirepowerMult=no      ; invoker firepower folds into the refreshed duration
Duration.ApplyArmorMultOnTarget=no  ; target armor divides the refreshed duration
Cumulative=no                       ; same-type instances stack
Cumulative.MaxCount=0               ; 0 = uncapped
Powered=no                          ; an unpowered carrier pauses the effect
Cloakable=no                        ; the carrier gains cloak ability
ForceDecloak=no                     ; attach decloaks the carrier
Unkillable=no                       ; clamps lethal damage; the carrier survives
PenetratesIronCurtain=no
AllowTransfer=                      ; a type conversion keeps the effect; default no for the type's own, yes for others
AllowTransfer.Convert=              ; overrides AllowTransfer for a type conversion
Animation=                          ; AnimType shown on the carrier
Animation.ResetOnReapply=no         ; refresh kills and recreates the AnimClass
Animation.TemporalAction=none       ; none/hides/temporal/paused/pausedtemporal
CumulativeAnimations=               ; per layer count, in attach order
CumulativeAnimations.RestartOnChange=yes ; no changes type in place
Animation.UseInvokerAsOwner=no
Animation.HideIfAttachedWith=       ; hide while these AttachEffectTypes are held
Tint.Color=255,0,0                  ; 0..255 per channel
Tint.Intensity=0.0
Tint.Cumulative=no
FirepowerMultiplier=1.0
ArmorMultiplier=1.0                 ; conditional block below
ArmorMultiplier.Chance=0.0
ArmorMultiplier.Delay=0
ArmorMultiplier.AffectsHouse=       ; owner/allies/enemies/neutral flags
ArmorMultiplier.HitAnim=            ; one plays when the multiplier applies
SpeedMultiplier=1.0
ROFMultiplier=1.0
WeaponRange.Multiplier=1.0
WeaponRange.ExtraRange=0.0          ; cells
WeaponRange.AllowWeapons=           ; empty list = every weapon
WeaponRange.DisallowWeapons=
Crit.Multiplier=1.0                 ; critical-hit block, see the crit page
Crit.ExtraChance=0.0
Crit.AllowWarheads=
Crit.DisallowWarheads=
DisableWeapons=no                   ; active effect answers Rearm
AffectsTarget=All                   ; All/None/Infantry/Units/Aircraft/Buildings
AffectTypes=                        ; only these TechnoTypes carry the effect
IgnoreTypes=                        ; never these TechnoTypes
Groups=                             ; ownership groups for Count gates
DiscardOn=                          ; comma-separated discard conditions
DiscardOn.Health.BelowPercent=0.0
DiscardOn.Health.AbovePercent=0.0
DiscardOn.Ammo.MinimumAmount=0
DiscardOn.Ammo.MaximumAmount=0
DiscardOn.Firing.Count=0
DiscardOn.Missions=                 ; carrier enters one of these Missions
DiscardOn.AIMissions=
DiscardOn.LandTypes=
DiscardOn.Sequences=
LaserTrail.Type=                    ; reserved; no LaserTrail owner yet
ExpireWeapon=                       ; WeaponType fired when the effect ends;
                                    ; ExpireWeapon.TriggerOn=expire/remove/
                                    ; death/discard (comma-separated flags)
ExpireWeapon.UseInvokerAsOwner=no   ; live invoker's current owner, else InvokerHouse
RevengeWeapon=                      ; WeaponType fired back at a damaging firer
RevengeWeapon.AffectsHouse=         ; owner/allies/enemies/neutral flags
RevengeWeapon.UseInvokerAsOwner=no  ; live invoker owner first, then InvokerHouse
ReflectDamage=yes/no                ; reflect a hit back at its firer
ReflectDamage.Warhead=              ; the reflected warhead
ReflectDamage.Override=             ; fixed damage instead of the mirror
ReflectDamage.Multiplier=1.0
ReflectDamage.Chance=1.0            ; 0..1 probability
ReflectDamage.Delay=0
ReflectDamage.AffectsHouse=         ; owner/allies/enemies/neutral flags
                                    ; (the .AffectsHouses spelling is honoured)
```

TechnoTypes weisen bei ihrer Erstellung Effekte auf sich selbst zu:

```ini
[TANK]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=                ; per-list-position attach delay, frames
AttachEffect.InitialDelays=         ; per-list-position initial delay, frames
AttachEffect.DurationOverrides=     ; per-list-position Duration override
AttachEffect.RecreationDelays=      ; per-list-position re-create delay, frames
OpenTopped.CheckTransportDisableWeapons= ; unset inherits [General]
OpenTopped.UseTransportRangeModifiers=   ; unset inherits [General]
```

Die Liste eines Landes wird bei der Erstellung eines Technos angehängt und
nach einem Besitzerwechsel erneut, wenn `AttachOnOwnerChange=yes` gilt (oder
der Vorgabewert `[General] AttachEffects.AttachOnOwnerChange`, wenn er fehlt):

```ini
[Americans]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=
AttachEffect.InitialDelays=
AttachEffect.DurationOverrides=
AttachEffect.RecreationDelays=
AttachEffect.AttachOnOwnerChange=no  ; anhängen, wenn der neue Besitzer dieses Land ist
```

`OpenTopped.CheckTransportDisableWeapons=yes` lässt einen Passagier in einem
offenen Transporter mit `OutOfRange` ablehnen, solange die Waffen des
Transporters deaktiviert sind (ein aktiver `DisableWeapons`-Effekt, ein
Wasm-Modul-Modifikator oder der Ares-Timer). Der Schlüssel des TechnoTyps
überschreibt `[General] OpenTopped.CheckTransportDisableWeapons`.

Sprengköpfe haben Auswirkungen auf die Detonation:

```ini
EXAMPLEWH
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=
AttachEffect.InitialDelays=          ; per-list-position first delay
AttachEffect.CumulativeSourceMaxCount=-1   ; negative = no cap
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

Waffen hängen Effekte beim Feuern an (`TechnoClass_FireAt_BeforeTruelyFire`):

```ini
[SOMEWEAPON]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=      ; per-list-position Duration override
AttachEffect.InitialDelays=          ; per-list-position first delay
AttachEffect.CumulativeSourceMaxCount=-1   ; negative = no cap
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

Waffen richten ihre Schüsse auf die gehaltenen Effekte des Trägers (`TechnoClass_CanFire 0x6FC339`):

```ini
[SOMEWEAPON]
AttachEffect.RequiredTypes=               ; carrier must hold these
AttachEffect.RequiredGroups=
AttachEffect.RequiredMinCounts=           ; per list position
AttachEffect.RequiredMaxCounts=
AttachEffect.Required.Any=no              ; any one suffices instead of all
AttachEffect.Required.Houses=             ; carrier's owner among these
AttachEffect.DisallowedTypes=
AttachEffect.DisallowedGroups=
AttachEffect.DisallowedMinCounts=
AttachEffect.DisallowedMaxCounts=
AttachEffect.Disallowed.Any=no
AttachEffect.Disallowed.Houses=
AttachEffect.CheckOnFirer=no              ; test the firer instead of the target
AttachEffect.IgnoreFromSameSource=no
AttachEffect.SameSourceOnly=no            ; match only same-source instances
```

Die Dauerfaktoren lesen die vorhandenen Kampfstufen. Jeder Typ-Schlüssel ist ein Phobos-Nullable: fehlt er, gilt der globale Stockwert. Die Stufen folgen `[General] Phobos=`, `no` hält sie also auch bei vorhandenen Schlüsseln heraus.

```ini
[CombatDamage]
OpenTransport.DamageMultiplier=1.0   ; global für die eigene Stufe des Passagiers
[BFRT]
OpenTopped.DamageMultiplier=         ; die Open-Topped-Stufe des Transports
[E1]
OpenTransport.DamageMultiplier=       ; die eigene Stufe des Passagiers
[BARRACKS]
OccupyDamageMultiplier=              ; die Besatzungsstufe eines belegbaren Gebäudes
[BUNKER]
BunkerDamageMultiplier=              ; die Stufe des Panzerbunkers
```

`OccupyDamageMultiplier` und `BunkerDamageMultiplier` sind `BuildingTypeExt`-Schlüssel: VERA20K liest sie nur aus einem `[BuildingTypes]`-Abschnitt, daher übernimmt ein Vehicle-/Infantry-/Aircraft-Abschnitt mit demselben Schlüssel weder den Wert noch schaltet er Phobos ein.

Dieselben `BuildingTypeExt`-Nullable-Regeln decken die Nachlade-Divisoren der Kampfstufen und die Wandgeräusche eines Panzerbunkers ab:

```ini
[CombatDamage]
OccupyROFMultiplier=1.0              ; globaler Nachlade-Divisor der Besatzung
BunkerROFMultiplier=1.0              ; globaler Nachlade-Divisor des Panzerbunkers
[AudioVisual]
BunkerWallsUpSound=                  ; globales Geräusch beim Einsteigen
BunkerWallsDownSound=                ; globales Geräusch beim Aussteigen
[BARRACKS]
OccupyROFMultiplier=                 ; fehlt: erbt [CombatDamage]
[BUNKER]
BunkerROFMultMultiplier=             ; Phobos-Schreibweise; fehlt: erbt [CombatDamage]
BunkerWallsUpSound=                  ; fehlt: erbt [AudioVisual]
BunkerWallsDownSound=                ; fehlt: erbt [AudioVisual]
```

`BunkerROFMultMultiplier` behält das doppelte `Mult` aus Phobos und gilt nur für Gebäude. Fehlt ein Geräusch, gilt die globale Einstellung. Ohne gleichnamigen Eintrag in der Soundliste schalten `none` und `<none>` das Geräusch ab. Andere unbekannte Namen wie `<default>` lassen die vorherige Auswahl bestehen. Alle vier Schlüssel folgen `[General] Phobos=`.

## Wo VERA20K es besitzt

- `rules/attach_effect.rs`: der `[AttachEffectTypes]`-Katalog (`AttachEffectTypeClass`, ein `Enumerable`, dessen Einträge bei jedem erreichten Regeldurchlauf ihren eigenen Abschnitt neu lesen und dabei den vorherigen Wert für einen fehlenden Schlüssel beibehalten).
- `rules/phobos_crit.rs` und `sim/combat/crit.rs`: der `Crit.*`-Block und der Gefechtskopfdurchgang pro Ziel; siehe [critical hits](phobos-critical-hit.md).
- `rules/warhead_type.rs`, `rules/weapon_type.rs` und `rules/object_type.rs`: die Sprengkopf-, Waffen- und TechnoType-seitigen `AttachEffect.*`-Listen sowie `OpenTopped.CheckTransportDisableWeapons`.
- `sim/attach_effect.rs`: Der Timing-Status einer Instanz und der AI-Walk pro Frame – anfängliche Verzögerung, Verzögerung bei der Neuerstellung, Daueraktualisierung, Dauertick und die Animation, die jeder Effekt zeigt (`AttachEffectClass::AI`).
- `sim/attach_effect/combat.rs`: ein gemeinsamer `AttachEffectAttachInfo`-Durchgang für Sprengkopfdetonationen und Waffenfeuer; `sim/combat/world_fire.rs` ruft den Waffendurchgang bei `FireAt_BeforeTruelyFire` auf.
- `sim/combat/world_fire.rs` und `sim/combat/rof.rs`: die Schadens- und Nachlade-Stufen der Besatzung und des Panzerbunkers lesen die Nullable-Werte des Gebäudetyps und fallen auf `[CombatDamage]` zurück.
- `sim/docking/bunker_link.rs`: die Wandgeräusche beim Ein- und Aussteigen lesen das Geräusch des Gebäudetyps und fallen auf `[AudioVisual]` zurück.
- `sim/game_entity/attach_effect.rs`: die trägerseitigen Befestigungsstellen (`CreateAndAttach` Gate, Stacking Counts, Source House).
- `sim/combat/world_receiver.rs`: Schadenszeit-Waffen – verfallen/Rachewaffen bei Tod (`0x702050`), reflektieren Schaden und den Durchgang pro Ziel, der AttachEffect-Listen und kritische Treffer vor dem nativen Bereichsschaden ausführt (`BulletClass_Detonate 0x46920B`, `MapClass_DamageArea 0x489286`).
- `sim/combat/fire_error.rs` und das waffenseitige Tor: `Required`/ `Disallowed` Typen und Gruppen, Zählungen, `CheckOnFirer`, `IgnoreFromSameSource`, `SameSourceOnly`, `Required.Any`/ `Disallowed.Any`, `Required.Houses`/`Disallowed.Houses` (`TechnoClass_CanFire 0x6FC339`); `DisableWeapons` antwortet Rearm (`0x6FC0C5`) und `OpenTopped.CheckTransportDisableWeapons` antwortet OutOfRange nach T32/T33 und vor T34 (`0x6FC5C7`).
- Darstellung: Der Tönungsblock speist die vorhandene Schadens-Tönungsspur; der `ForceDecloak` eines Trägers durchläuft die Original-Cloak-Übergänge.
- `sim/world/fly_process.rs`: die Geschwindigkeit eines Flugzeugs. Wie in Phobos (`0x4CDA78`) wirken `SpeedMultiplier`, der Geschwindigkeitsbonus des Hauses, eine Tempokiste und ein Rang mit `FASTER` auch auf Flugzeuge. Eine Tempokiste gibt einem Flugzeug ihren Faktor nur mit eingeschaltetem Ares; das Original lässt Flugzeuge aus.

Mit `ApplyPerTargetEffectsOnDetonate=yes` wirken Effekte auf einzelne Ziele vor der Hauptwirkung, etwa der Gedankenkontrolle. Bei positivem `CellSpread` wird jedes Boden- und Luftziel in Reichweite einmal geprüft.

## Reste

- `LaserTrail.Type` wird als Rohschlüsseltext beibehalten: VERA20K hat noch keinen LaserTrail-Katalog oder Trail-Besitzer, daher wird kein Trail gezeichnet.
- `AllowTransfer` und `AllowTransfer.Convert` gelten nur für eine Typumwandlung: Die eigenen Effekte des alten Typs entfallen, sofern der Schlüssel sie nicht behält oder der neue Typ sie ebenfalls anhängt; fremde Effekte bleiben, sofern der Schlüssel oder `AffectTypes`/`IgnoreTypes`/`AffectsTarget` den neuen Typ nicht ausschließt; danach wird die Liste `AttachEffect.AttachTypes` des neuen Typs angehängt. Von einem Techno auf ein anderes geht noch kein Effekt über.
- `Duration.ApplyFirepowerMult` und `Duration.ApplyArmorMultOnTarget` falten die aktuelle Feuerkraft des Aufrufers und die aktuelle Panzerung des Ziels in `RefreshDuration`, auch bei einer Override-Dauer. Eine aktualisierte Animation folgt `Animation.ResetOnReapply`; ein temporal eingefrorenes Ziel wendet `Animation.TemporalAction` in seinem Temporal-Durchlauf an; und eine kumulative Liste mit `CumulativeAnimations.RestartOnChange=no` ändert den Typ der vorhandenen AnimClass an Ort und Stelle und behält den Prozentwert durch `End`. `DiscardOn.OwnerChange.IgnoreRevertOnExit` liest das Transport-Exit-Revert-Latch; `Passengers.SyncOwner` hält es, während ein Passagier beim Verlassen des Transports seinen ursprünglichen Besitzer zurückerhält.
- Der Dauer-Panzerungsfaktor faltet jetzt die Einheitenpanzerung, die Kategorie-Panzerung des Besitzerlandes, das unbedingte AttachEffect-Produkt und die STRONGER-Rangstufe; bei der Konstruktion multipliziert zusätzlich der eigene unbedingte `ArmorMultiplier` des neuen Typs in diesen Divisor, und ein erneutes Anhängen wendet seinen eigenen `DurationOverrides`-Wert an. Der bedingte AttachEffect-Panzerungszweig, dessen Chance pro Effekt mit Sprengkopf und Quellhaus gezogen wird, fehlt noch. Der Feuerkraftfaktor faltet jetzt die Besatzungs-, Bunker- und typbezogenen Open-Topped-/Transport-Stufen über ihren Globals.
