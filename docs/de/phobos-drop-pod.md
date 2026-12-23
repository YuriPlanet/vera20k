---
layout: default
title: "Fallschirme pro Typ"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Fallschirme pro Typ

Jeder VERA20K-Build enthält diese Phobos-Funktion. Regeln, Modus oder Karte schalten Phobos mit einem dieser Schlüssel oder mit `[General] Phobos=yes` ein; mit Retail-Daten bleibt der Schalter aus, und nur die Ares-/Stock-Globals bestimmen den Flug.

Ares' `Type=DropPod`-Superwaffe setzt Infanterie in einer Kapsel ab. Ein Nicht-Building-`TechnoType` kann Flug, Landung, Waffe und Aussehen der Kapsel überschreiben; ein fehlender Schlüssel erbt die vorige Ebene und letztlich den Ares-/Stock-Globalwert, `<default>` setzt den Typwert auf den Globalwert zurück, und `none` löscht den eigenen Wert.

```ini
[InfantryTypes]
0=E1
[E1]
DropPod.Height=900
DropPod.Speed=40
DropPod.Angle=1.2
DropPod.Trailer=SMOKEY
DropPod.Trailer.SpawnDelay=4
DropPod.Trailer.Attached=yes
DropPod.Weapon=CRAPOD
DropPod.Weapon.HitLandOnly=yes
```

- `[TechnoType] DropPod.Angle=` (double, Vorgabe `[General] DropPodAngle=`): der Sinkwinkel im Bogenmaß. Der Eintrittspunkt liegt `height / tan(angle)` seitlich der Landezelle.
- `[TechnoType] DropPod.AtmosphereEntry=` (Animation, Vorgabe `[AudioVisual] AtmosphereEntry=`): die Eintrittsanimation an der Startkoordinate. `none` löscht sie.
- `[TechnoType] DropPod.GroundAnim=` (Animation-Liste): die Landeanimation. Eintrag 0 gilt für die normale, Eintrag 1 für die Out-of-Map-Landung; eine Ein-Eintrag-Liste nutzt Eintrag 0 für beide. Eine leere Liste lässt den vorherigen Wert stehen, wie bei Phobos. Vorgabe: `[General] DropPod=`.
- `[TechnoType] DropPod.AirImage=` (SHP, Vorgabe `POD`): das Bild, das eine Infanterie während des Kapselflugs zeichnet. `none` zeichnet keinen Körper, `<default>` nutzt `POD`. Nur Infanterie nutzt es: Die Kapsel ersetzt den Körper wie bei Phobos.
- `[TechnoType] DropPod.Height=` (integer, Vorgabe `[General] DropPodHeight=`): die Eintrittshöhe in Leptons.
- `[TechnoType] DropPod.Puff=` (Animation, Vorgabe `[AudioVisual] DropPodPuff=`): die Landestaubanimation.
- `[TechnoType] DropPod.Speed=` (integer, Vorgabe `[General] DropPodSpeed=`): die Sinkgeschwindigkeit. Die wirksame Geschwindigkeit ist mindestens `height / 10 + 2`, damit ein kleiner Wert die Kapsel nicht anhält.
- `[TechnoType] DropPod.Trailer=` (Animation, Vorgabe `[General] DropPodTrailer=`, sonst `SMOKEY`, wenn diese Animation existiert): die Flugspur an der vorherigen Koordinate der Kapsel.
- `[TechnoType] DropPod.Trailer.SpawnDelay=` (integer, Spielframes, Vorgabe 6): das Spurintervall. Die Spur entsteht, wenn `Frames seit Bewegungsbeginn % Intervall == 1`. Ein nicht positiver Wert wird auf 1 begrenzt statt durch null zu teilen.
- `[TechnoType] DropPod.Trailer.Attached=` (boolean, Vorgabe no): bindet die Spur an die Kapsel, sodass sie ihr folgt.
- `[TechnoType] DropPod.Weapon=` (Weapon, Vorgabe `[General] DropPodWeapon=`): die Waffe, mit der die Kapsel die Landezelle beschießt. `none` löscht sie.
- `[TechnoType] DropPod.Weapon.HitLandOnly=` (boolean, Vorgabe no): kein Beschuss im Sinkflug; die Waffe feuert einmal an der Landekoordinate. Die Explosion wird nach der Landeanimation und vor `Mark(DOWN)` und dem Streuen abgerechnet, wie bei Phobos' `DetonateAt`.

Der Phobos-Schalter bleibt aus, solange kein Spiel einen dieser Schlüssel, `[General] Phobos=yes` oder die Option Phobos einschaltet. Ein Stock-Spiel liest daher keine Überschreibung und spielt die bestehende Ares-/Stock-Kapsel.

## Native Stellen

- Schlüssel: Phobos `DroppodTypeClass::LoadFromINI` (`src/New/Type/Affiliated/DroppodTypeClass.cpp`) liest `DropPod.Angle`, `AtmosphereEntry`, `GroundAnim`, `AirImage`, `Height`, `Puff`, `Speed`, `Trailer`, `Trailer.SpawnDelay`, `Trailer.Attached`, `Weapon` und `Weapon.HitLandOnly` in dieser Reihenfolge. Ein Nicht-Building-`TechnoTypeExt::LoadFromINI` erzeugt den Typ; ein Building setzt ihn zurück.
- Vorgaben: `DroppodTypeClass.h` setzt `Trailer_SpawnDelay = 6`, `Trailer_Attached = false` und `Weapon_HitLandOnly = false`; alle anderen Felder sind `Nullable` und fallen über `Get` auf den genannten Stock-/Ares-Globalwert zurück.
- Flug: `DEFINE_HOOK(0x4B5B70, DroppodLocomotionClass_ILoco_Process, 0x5)` berechnet Winkel, `max(Speed, height / 10 + 2)`, die Spur bei `timeSinceCreation % delay == 1` und den Beschuss bei `timeSinceCreation % max(ROF, 3) == 1`.
- Move_To: `DEFINE_HOOK(0x4B607D, DroppodLocomotionClass_ILoco_MoveTo, 0x8)` setzt das Out-of-Map-Flag aus dem Ziel (Stock prüft den verschobenen Eintrittspunkt), verschiebt den Eintrittspunkt um `height / tan(angle)`, unlimbot nach Süden und erzeugt `AtmosphereEntry` an diesem Punkt.
- Landung: Derselbe Process-Hook erzeugt `Puff` und `GroundAnim[OutOfMap]`, ruft bei `HitLandOnly` `WeaponTypeExt::DetonateAt` auf, entfernt `LaserTrail`-Einträge mit `DroppodOnly` und markiert danach herunter und streut.
- Zeichnen: `DEFINE_HOOK(0x519168, InfantryClass_Draw_Droppod, 0x5)` ersetzt das gezeichnete SHP durch `AirImage.Get([General] PodImage)`, also das Stock-`POD.SHP`.
- Quellen: `src/New/Type/Affiliated/DroppodTypeClass.cpp`, `DroppodTypeClass.h` und `src/Ext/TechnoType/Body.cpp`.

## VERA20K-Zuordnung

- `rules/object_type/phobos_drop_pod.rs`: `PhobosDropPod` hält die Rohwerte; `ResolvedDropPod` legt sie über `AresDropPodGlobalRules`. `DropPod.GroundAnim` behält Roh Namen, weil ART erst nach den Regelschritten lädt; `DropPod.Trailer.SpawnDelay`, `Trailer.Attached` und `Weapon.HitLandOnly` nutzen die nicht-nullable `Valueable`-Leser.
- `rules/native_processing/pass_techno.rs`: Jeder Nicht-Building-TechnoType liest den Block in `phobos_read`, sodass die Schlüssel allein Phobos einschalten.
- `rules/native_processing/processed_type.rs`, `type_projections.rs`, `ruleset/loading.rs`: Die Werte reisen mit den verarbeiteten Regeln und werden auf `ObjectType` projiziert.
- `sim/superweapon/drop_pod.rs`: `resolve_drop_pod` wählt die Typwerte; Move_To, Flug, Spur, Beschuss und Landung nutzen den bestehenden Pfad. `HitLandOnly` feuert vor `Mark(DOWN)` und dem Streuen.
- `app/presentation/instances/helpers.rs`, `shp.rs`, `render/sprite_atlas*.rs`: Der Kapselkörper ist ein eigenes SHP als Frame 0 mit der Legacy-Palette des Infanteriekörpers; der Atlas nimmt das Bild auf, ein ausdrückliches `none` zeichnet nichts.
- `rules/ruleset/config_hash.rs`: `phobos-drop-pod-v1`, nur wenn Phobos an ist und mindestens ein Typ einen Wert schreibt.

## Restpunkte

- Phobos' `LaserTrail`-Liste und das Löschen über `DroppodOnly` fehlen: VERA20K hat keine LaserTrail-Laufzeit, `LaserTrail.Type=` bleibt roher ART-Text, und die Kapsel zeichnet die bisherige Spuranimation.
- `DropPod.AirImage` erreicht nur Infanterie. Phobos dokumentiert dieselbe Einschränkung.
- Die Namen von `AtmosphereEntry`, `Puff`, `GroundAnim` und `Trailer` werden über den bestehenden Animationspfad erzeugt und bei fehlender Animation übersprungen. Phobos' `AnimTypeClass::Find` liefert für unbekannte Namen ebenfalls null.