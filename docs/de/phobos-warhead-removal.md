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
