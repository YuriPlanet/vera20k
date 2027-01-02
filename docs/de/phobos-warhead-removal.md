---
layout: default
title: "Phobos-Warhead: Entfernen, Töten, Parasiten und Flächenkontrolle"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Warhead: Entfernen, Töten, Parasiten und Flächenkontrolle

Jeder VERA20K-Build enthält diese Phobos-Warhead-Schlüssel. Jeder Schlüssel wird über den Phobos-Schalter gelesen: Regeln, Modus oder Karte mit einem dieser Schlüssel schalten Phobos für das Spiel ein, ebenso `[General] Phobos=yes`. Bei ausgeschaltetem Schalter bleibt das ursprüngliche gamemd-Verhalten erhalten.

```ini
[SOMEWARHEAD]
RemoveDisguise=no              ; boolesch, Standard no
RemoveMindControl=no           ; boolesch, Standard no
RemoveMindControl.Silent=      ; Nullable-Boolean, Standard aus [AudioVisual]
CanKill=yes                    ; boolesch, Standard yes
RemoveParasite=                ; Nullable-Boolean, Standard Schaden < 0
RemoveParasite.Allow=          ; TechnoType-Liste
RemoveParasite.Disallow=       ; TechnoType-Liste
CellSpread.Cylinder=no         ; boolesch, Standard no

[AudioVisual]
RemoveMindControl.Silent=no              ; boolesch, Standard no
MindControl.Permanent.ReplaceSilent=no   ; boolesch, Standard no
```

- `RemoveDisguise=yes` entfernt die getragene Tarnung eines getroffenen Ziels, auch die Standardtarnung eines `PermaDisguise`-Ziels.
- `RemoveMindControl=yes` befreit ein Ziel aus einer normalen Gedankenkontroll-Verbindung und stellt seine ursprüngliche Fraktion vor den späteren Ziel-Effekten wieder her; permanente Kontrolle bleibt unberührt. `RemoveMindControl.Silent` unterdrückt den `MindClearedSound`; ohne Wert gilt `[AudioVisual] RemoveMindControl.Silent`. Ersetzt Ares permanente Kontrolle eine normale, übernimmt der Wert `[AudioVisual] MindControl.Permanent.ReplaceSilent`.
- `CanKill=no` lässt ein Ziel bei 1 Gesundheit überleben, wenn das Paket sonst tödlich wäre, wie ein AttachEffect-`Unkillable`-Ziel; wirksam nach dem Schild und vor den Abwehrstufen.
- `RemoveParasite` regelt, ob ein Treffer den Parasiten entfernt. Ohne Wert entfernt negativer Rohschaden ihn (Originalregel); `no` behält ihn, `yes` entfernt ihn auch bei positivem Schaden. `Allow` beschränkt die Entfernung auf die gelisteten Parasitentypen, `Disallow` schließt sie aus.
- `CellSpread.Cylinder=yes` misst die CellSpread-Distanz nur in der horizontalen Ebene, sodass Luft- und Bodenziele dieselbe Fläche haben; Flächenschaden, Zielsammlung und Geländeeinträge nutzen die Horizontaldistanz.

## Besitz, Gebäude, Fluchtverhinderung und weitere Zieleffekte

```ini
[SOMEWARHEAD]
ChangeOwner=no                         ; boolesch, Standard no
ChangeOwner.SetAsMindControl=no        ; boolesch, Standard no
ChangeOwner.MindControlAnim=            ; Animationstyp
BuildingSell=no                        ; boolesch, Standard no
BuildingSell.IgnoreUnsellable=no       ; boolesch, Standard no
BuildingUndeploy=no                    ; boolesch, Standard no
BuildingUndeploy.Leave=no              ; boolesch, Standard no
PreventCrewEscape=no                   ; boolesch, Standard no
PreventPassengerEscape=no              ; boolesch, Standard no
PreventOccupantEscape=no               ; boolesch, Standard no
PenetratesIronCurtain=                 ; Nullable-Boolean, ohne Wert Originalverhalten
PenetratesForceShield=                 ; Nullable-Boolean, erbt PenetratesIronCurtain
Taunt=no                               ; boolesch, Standard no
ReverseEngineer=no                     ; boolesch, Standard no
TransactMoney=0                        ; Ganzzahl, Standard 0
TransactMoney.Display=no               ; boolesch, Standard no
TransactMoney.Display.Houses=all       ; AffectedHouse
TransactMoney.Display.AtFirer=no       ; boolesch, Standard no
TransactMoney.Display.Offset=0,0       ; zwei Ganzzahlen
```

- `ChangeOwner=yes` überträgt jedes Ziel an die Schussfraktion; `SetAsMindControl=yes` setzt zusätzlich das zieleigene Gedankenkontroll-Flag und kann den `MindControlAnim`-Ring abspielen. Bereits kontrollierte Ziele und bei der Kontrollform psychisch immune Ziele lehnen die Änderung ab.
- `BuildingSell=yes` startet den Verkaufsbefehl der KI, `IgnoreUnsellable=yes` überspringt die Verkaufsprüfung. `BuildingUndeploy=yes` verlangt `UndeploysInto`, setzt nach den Original-Auspackbedingungen das Archivziel auf die Gebäudezelle (bei Fundamenten über 2 Feldern um eins versetzt) und verkauft mit dem KI-Befehl. `BuildingUndeploy.Leave` ersetzt dieses Ziel durch die bedrohungsgewichtete Phobos-Rückzugszelle: Kosten bewaffneter nicht verbündeter Einheiten im Umkreis von 20 Feldern werden in 16 Richtungen gewichtet, die stärkste Richtung (oder eine Zufallsrichtung ohne Bedrohung) gewählt, 14 Felder versetzt und ein passierbares `width + 2`-mal-`height + 2`-Fundament für die ausgepackte Einheit gesucht.
- `PreventCrewEscape=yes` verhindert die Freigabe von Besatzung beim Töten; `PreventPassengerEscape=yes` tötet Passagiere beim Fahrzeugtod statt sie freizugeben; `PreventOccupantEscape=yes` tötet die Gebäudebesatzung vor der Zerstörung.
- `PenetratesIronCurtain` lässt Schaden durch den Eisernen Vorhang, `PenetratesForceShield` durch das Kraftfeld, wobei der ungesetzte zweite Wert den ersten erbt. Bei negativem Schaden erzwingt ein ausdrückliches `no` Unverwundbarkeit; ungesetzte Schlüssel behalten das Originalverhalten.
- `Taunt=yes` setzt bei einem überlebenden Ziel ohne Ares-Fahrertod die Mission auf Angriff des Schützen.
- `ReverseEngineer=yes` lässt die Schussfraktion den Ares-Reverse-Engineering-Typ des getroffenen Ziels aufzeichnen; `MultiplayPassive`-Fraktionen werden übersprungen.
- `TransactMoney` bucht einmal pro Detonation Guthaben auf das Konto der Schussfraktion oder davon ab; `Display=yes` zeigt den Betrag, gefiltert über `Houses`, verankert am Schützen bei `AtFirer` und um `Offset` Pixel verschoben.

## Konvertierung, Waffen, Rückzug, Sicht und weitere Präfixe

```ini
[SOMEWARHEAD]
Convert0.From=E1,INIT             ; TechnoType-Liste, optional
Convert0.To=ENGINEER             ; Zieltyp, Pflicht; erstes passendes Paar gewinnt
Convert0.AffectsHouse=all        ; alter Alias .AffectedHouses
Convert.From= / Convert.To=      ; Altform überschreibt Paar 0 oder hängt an
NotHuman.DeathSequence=-1        ; Ganzzahl; positiv 1..5 begrenzt auf Die1..Die5
LaunchSW=                        ; Indexliste aus [SuperWeaponTypes]
LaunchSW.RealLaunch=no           ; boolesch
LaunchSW.IgnoreInhibitors=no     ; boolesch
LaunchSW.IgnoreDesignators=no    ; boolesch
LaunchSW.DisplayMoney=no         ; boolesch
LaunchSW.DisplayMoney.Houses=all ; AffectedHouse
LaunchSW.DisplayMoney.Offset=0,0 ; zwei Ganzzahlen
SpawnsCrate0.Type=               ; [Powerups]-Name; i=0 auch SpawnsCrate.Type
SpawnsCrate0.Weight=1            ; Gewicht; i=0 auch SpawnsCrate.Weight
KillWeapon=                      ; WeaponType, auch ohne Quelle
KillWeapon.OnFirer=              ; WeaponType, benötigt Quelle
KillWeapon.AffectsHouse=all       ; alter Alias .AffectsHouses
KillWeapon.AffectsTarget=all      ; alter Alias .Affects
KillWeapon.OnFirer.AffectsHouse=all
KillWeapon.OnFirer.AffectsTarget=all
AffectsUnderground=no            ; boolesch
Reveal=0                         ; Ganzzahl; positiv Flächenaufdeckung, negativ ganze Karte
MergeBuildingDamage=             ; Nullable-Boolean, ungesetzt erbt [CombatDamage]

[CombatDamage]
MergeBuildingDamage=no           ; boolesch
```

- `ConvertN` läuft nummerierte Paare der Reihe nach ab, prüft `From` (leer bedeutet jedes konvertierbare Infanterie-/Einheiten-/Flugzeugziel) und wandelt es an Ort und Stelle in `To` um; `AffectsHouse` filtert die Schussfraktion, die unnummerierten Altkeys überschreiben Paar 0.
- `NotHuman.DeathSequence` wählt für `NotHuman=yes`-Infanterie die Todesanimation: positiv auf 1..5 für `Die1..Die5` begrenzt; ungesetzt oder nicht positiv bleibt `Die1`.
- `LaunchSW` startet Superwaffen nach `[SuperWeaponTypes]`-Index bei der Detonation und prüft Guthaben, Inhibitoren und Designatoren (Ignore* umgehen sie); ohne `RealLaunch` werden Ladetimer gespeichert und wiederhergestellt, mit `RealLaunch` muss die Superwaffe aktiv, bereit und nicht pausiert sein.
- `SpawnsCrate0.Type/Weight` wählt einen `[Powerups]`-Namen über die Phobos-Gleitkomma-Gewichtung und platziert die Kiste an der Einschlagzelle; jede Detonation zieht einen Szenario-Zufallswert.
- `KillWeapon` detoniert eine Waffe am getroffenen Ziel, `KillWeapon.OnFirer` am Schützen. Der Opfertyp unterdrückt alles mit `SuppressKillWeapons=yes` oder filtert per `SuppressKillWeapons.Types`.
- `AffectsUnderground` lässt Flächenschaden auch lebende, nicht unverwundbare Einheiten in der Untergrundebene im Radius treffen.
- `Reveal` mit positivem Wert deckt das Gebiet für den aktuellen Spieler auf (wenn er die Schussfraktion kontrolliert oder verbündet ist); negativ deckt es die ganze Karte für die Schussfraktion auf.
- `MergeBuildingDamage` fasst die mehrfachen Zelltreffer eines Gebäudes zu einem Treffer mit Distanz 0 zusammen, skaliert mit den CellSpread-Distanzfaktoren.

## Rückkehr-Warheads und kartenweite Detonation

```ini
[SOMEWARHEAD]
ReturnWarhead=                         ; WarheadType, optional
ReturnWarhead.Damage=0                 ; Ganzzahl
ReturnWarhead.Chance=1.0               ; Gleitkommazahl
ReturnWarhead.FullDetonation=yes       ; boolesch, Standard yes
ReturnWarhead.AffectsTarget=all        ; AffectedTarget
ReturnWarhead.AffectsHouse=all         ; AffectedHouse

[CombatDamage]
ReturnWarhead.ApplyChancePerTarget=no  ; boolesch, Standard no
DetonateOnAllMapObjects=no             ; boolesch, Standard no
DetonateOnAllMapObjects.Full=yes       ; boolesch, Standard yes
DetonateOnAllMapObjects.RequireVerses=no ; boolesch, Standard no
DetonateOnAllMapObjects.AffectsTarget= ; alter Alias .AffectTargets
DetonateOnAllMapObjects.AffectsHouse=  ; alter Alias .AffectHouses
DetonateOnAllMapObjects.AffectTypes=   ; TechnoType-Liste
DetonateOnAllMapObjects.IgnoreTypes=   ; TechnoType-Liste
```

- `ReturnWarhead` detoniert nach einem Treffer den genannten Warhead am ursprünglichen Schützen; `Chance` entscheidet pro Ziel bei `[CombatDamage] ReturnWarhead.ApplyChancePerTarget=yes`, sonst mit einem gemeinsamen Wurf je Detonation. `FullDetonation=yes` führt eine volle Detonation aus, `no` sendet ein Flächenschadenereignis; `AffectsTarget` und `AffectsHouse` filtern die Opferseite.
- `DetonateOnAllMapObjects=yes` lässt ein echtes Geschoss seinen Warhead an jedem geeigneten Objekt der Karte detonieren und überspringt den normalen Cluster-Rumpf. Es verlangt nicht-`None`-Werte für `AffectsTarget` und `AffectsHouse`; `AffectTypes` läuft die Typenliste ab (kategoriegefiltert in der Reihenfolge Aircraft, Building, Infantry, Unit), `IgnoreTypes` und `RequireVerses` filtern Ziele. `Full=yes` führt an jedem Ziel eine verschachtelte Empfänger-Detonation aus; `Full=no` wendet an den Zielkoordinaten `DamageAreaWithTarget`-Flächenschaden mit dem skalierten Geschossschaden an. Verschachtelte Detonationen sind gegen Rekursion markiert.

## Transport-Durchdringung, Gaps, Unlimbo und Empfänger-Seiteneffekte

```ini
[SOMEWARHEAD]
CreateGap=0                         ; Ganzzahl, Standard 0
UnlimboDetonate=no                  ; boolesch, Standard no
UnlimboDetonate.ForceLocation=no    ; boolesch, Standard no
UnlimboDetonate.KeepTarget=yes      ; boolesch, Standard yes
UnlimboDetonate.KeepSelected=yes    ; boolesch, Standard yes
PenetratesTransport.Level=0         ; Ganzzahl, Standard 0
PenetratesTransport.PassThrough=1.0 ; Gleitkomma, Standard 1.0
PenetratesTransport.FatalRate=0.0   ; Gleitkomma, Standard 0.0
PenetratesTransport.DamageMultiplier=1.0 ; Gleitkomma, Standard 1.0
PenetratesTransport.DamageAll=no    ; boolesch, Standard no
PenetratesTransport.CleanSound=     ; Soundname, Standard keiner
ApplyPerTargetEffectsOnDetonate=    ; Nullable-Boolean, erbt [CombatDamage]

[TRNS]
PenetratesTransport.Level=          ; Nullable-Ganzzahl, erbt global
PenetratesTransport.PassThroughMultiplier=1.0 ; Gleitkomma
PenetratesTransport.FatalRateMultiplier=1.0   ; Gleitkomma
PenetratesTransport.DamageMultiplier=1.0      ; Gleitkomma

[CombatDamage]
PenetratesTransport.Level=10        ; Ganzzahl, Standard 10
ApplyPerTargetEffectsOnDetonate=yes ; boolesch, Standard yes
```

- `PenetratesTransport` schädigt Passagiere eines Transportziels, wenn die Warhead-Stufe die des Transports (oder den globalen Standard) übersteigt. `PassThrough` und `FatalRate` werden je Ziel mit den Typmultiplikatoren des Transports gewürfelt; `DamageAll=yes` läuft alle geeigneten Passagiere in Fracht-Reihenfolge ab, sonst wird ein Passagier gleichmäßig gewählt. Ein tödlicher Treffer nutzt die Stärke des Passagiers ohne Verteidigung; ein nichttödlicher Treffer `ceil(Schaden * Warhead-Multiplikator * Transport-Multiplikator)`. Das Töten des vorderen Gunners eines `Gunner=yes`-Bodentransports übergibt den Gunner-Platz an den neuen Frachtkopf; ein geleerter Frachtraum spielt `CleanSound`.
- `CreateGap > 0` löscht die Aufdeckungs- und Bodenklar-Bits des aktuellen Spielers und schreibt Schattenzähler 1 / Gap-Zähler 0 im Radius `CreateGap + 0.5`, wenn die Schussfraktion feindlich ist und kein aktiver SpySat besteht. Ein negativer Wert maskiert jede nicht verbündete, nicht besiegte Fraktion ohne SpySat neu.
- `UnlimboDetonate=yes` hängt bei einer `LimboLaunch`-Waffe den im Limbo befindlichen Schützen wieder an das Geschoss. Bei der Detonation wird der Besitzer am Einschlag oder an einem nahen passierbaren 1x1-Feld (ohne `ForceLocation=yes`) entlimboed; `KeepTarget` behält das ursprüngliche Ziel, ein Luftziel lässt die Einheit mit Phobos-Fallschirmmarker fallen, und eine abgelehnte Platzierung versetzt den Besitzer an die Zielkoordinate und fügt C4-Selbstschaden zu. Bei `KeepSelected=yes` behält ein ausgewählter Limbo-Launcher während des Flugs eine verborgene Auswahlmarke und wird nach erfolgreichem Entlimbo wieder ausgewählt; `UnselectAll` löscht diese Marke.
- `ApplyPerTargetEffectsOnDetonate=no` überspringt nach dem Detonationspräfix den Detonations-Pro-Ziel-Durchgang und führt ihn im Schadensempfänger für jedes Ziel mit Nicht-Null-Schaden aus, mit frischen Crit- und ReturnWarhead-Würfen.

## Native Stellen

- Phobos `WarheadTypeExt::DetonateOnOneUnit` (`Ext/WarheadType/Detonate.cpp`) führt `RemoveMindControl` und `RemoveDisguise` vor Schild-, AttachEffect- und Crit-Blöcken aus.
- Phobos `CaptureManagerExt::FreeUnit` (`Ext/CaptureManager/Body.cpp`) und `Misc/Hooks.Ares.cpp` liefern die beiden Silent-Flags.
- Phobos `TechnoClass_ReceiveDamage_Shield` (`0x701900`, `Ext/Techno/Hooks.ReceiveDamage.cpp`) enthält den `CanKill`/`Unkillable`-Clamp.
- Phobos `FootClass_ReceiveDamage_RemoveParasite` (Hook `0x4D73DE`, `Ext/WarheadType/Hooks.cpp`) ersetzt die Parasitenfreigabe bei negativem Schaden.
- Phobos `MapClass_DamageArea`-Hooks `0x489430`, `0x4894C1`, `0x48979C`, `0x4897C3`, `0x48985A` und `0x4898BF` ersetzen die Z-Eingabe der Distanzberechnung; `getCellSpreadItemsExt` nutzt dieselbe Zylinderregel.

## Zuständigkeit in VERA20K

- `rules/warhead_type.rs`, `rules/mind_control_rules.rs`: Schlüssel und Standardwerte.
- `sim/combat/crit.rs`: Entfernen von Tarnung/Gedankenkontrolle pro Ziel sowie Zylinder-Zielsammlung.
- `sim/capture_manager.rs`: stilles `free_unit_with_silent` und der Ares-Ersatzpfad.
- `sim/attach_effect/combat.rs`: gemeinsamer `Unkillable`/`CanKill`-Clamp.
- `sim/combat/parasite.rs`: der `FootClass`-Parasitenpräfix.
- `sim/combat/combat_aoe.rs`: Zylinderdistanz für Flächenschaden und Gelände.
- `sim/combat/crit.rs`: `TransactMoney` pro Detonation sowie pro Ziel `ChangeOwner`, Gebäudeverkauf/-abbau, `Taunt` und `ReverseEngineer`.
- `sim/capture_manager.rs`, `sim/capture_manager_state.rs`: zieleigenes Kontroll-Flag und Ring für `ChangeOwner.SetAsMindControl`.
- `sim/combat/receiver_death.rs`: die drei `Prevent*Escape`-Schalter.
- `sim/combat/receiver_call.rs`: Durchdringen von Eisernem Vorhang und Kraftfeld.
- `sim/reverse_engineering.rs`: Warhead-ausgelöstes Ares-Reverse-Engineering.
- `sim/superweapon/phobos_launch.rs`: `LaunchSW`-Starts und -Anzeige.
- `sim/crates.rs`: `SpawnsCrate`-Platzierung.
- `sim/world/infantry_death.rs`: `NotHuman.DeathSequence`.
- `sim/world/shroud_refresh.rs`: `Reveal` für Gebiet und ganze Karte.
- `sim/combat/world_receiver.rs`, `sim/combat/combat_aoe.rs`: `KillWeapon`, `AffectsUnderground` und `MergeBuildingDamage`; `sim/game_entity/type_conversion.rs`: `ConvertN` nutzt die Typkonvertierung wieder.
- `sim/combat/crit.rs`: `BuildingUndeploy.Leave`-Rückzugssuche, `ReturnWarhead`, `PenetratesTransport` und der Empfänger-Hook-Pfad für `ApplyPerTargetEffectsOnDetonate=no`.
- `sim/combat/world_receiver.rs`: `DetonateOnAllMapObjects`-Kartendetonation und `UnlimboDetonate`.
- `sim/world/shroud_refresh.rs`, `sim/vision/mod.rs`: `CreateGap`-Schatten-Schreibvorgänge.
- `sim/combat/world_fire.rs`, `sim/combat/parasite.rs`: Limbo-Launcher-Besitzeranhängung für `UnlimboDetonate`.
