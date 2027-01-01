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
- `BuildingSell=yes` startet den Verkaufsbefehl der KI, `IgnoreUnsellable=yes` überspringt die Verkaufsprüfung. `BuildingUndeploy=yes` verlangt `UndeploysInto`, setzt nach den Original-Auspackbedingungen das Archivziel auf die Gebäudezelle (bei Fundamenten über 2 Feldern um eins versetzt) und verkauft mit dem KI-Befehl. `BuildingUndeploy.Leave` wird gelesen, die genaue bedrohungsgewichtete Rückzugssuche ist aber noch nicht portiert; die Gebäudezelle bleibt das Ziel.
- `PreventCrewEscape=yes` verhindert die Freigabe von Besatzung beim Töten; `PreventPassengerEscape=yes` tötet Passagiere beim Fahrzeugtod statt sie freizugeben; `PreventOccupantEscape=yes` tötet die Gebäudebesatzung vor der Zerstörung.
- `PenetratesIronCurtain` lässt Schaden durch den Eisernen Vorhang, `PenetratesForceShield` durch das Kraftfeld, wobei der ungesetzte zweite Wert den ersten erbt. Bei negativem Schaden erzwingt ein ausdrückliches `no` Unverwundbarkeit; ungesetzte Schlüssel behalten das Originalverhalten.
- `Taunt=yes` setzt bei einem überlebenden Ziel ohne Ares-Fahrertod die Mission auf Angriff des Schützen.
- `ReverseEngineer=yes` lässt die Schussfraktion den Ares-Reverse-Engineering-Typ des getroffenen Ziels aufzeichnen; `MultiplayPassive`-Fraktionen werden übersprungen.
- `TransactMoney` bucht einmal pro Detonation Guthaben auf das Konto der Schussfraktion oder davon ab; `Display=yes` zeigt den Betrag, gefiltert über `Houses`, verankert am Schützen bei `AtFirer` und um `Offset` Pixel verschoben.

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
