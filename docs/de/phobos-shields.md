---
layout: default
title: "Optionale Phobos-Schilde"
lang: de
---

# Optionale Phobos-Schilde <a id="optional-phobos-shields"></a>

[English](../phobos-shields.md) · [简体中文](../zh-CN/phobos-shields.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um `[ShieldTypes]` zu registrieren, binden Sie einen Techno mit `ShieldType=` und lesen Sie die `Shield.*`-Überschreibungen auf der Sprengkopfseite. Standard-Builds haben keinen Schildstatus und lassen den Empfänger von gamemd unberührt.

```ini
[ShieldTypes]
0=SOMESHIELDTYPE

[SOMESHIELDTYPE]                    ; ShieldType
Strength=0                          ; integer
InitialStrength=0                   ; integer, defaults to Strength
Armor=none                          ; ArmorType
InheritArmorFromTechno=false        ; boolean
InheritArmor.Allowed=               ; List of TechnoTypes
InheritArmor.Disallowed=            ; List of TechnoTypes
ApplyArmorMult=                     ; boolean, defaults to [CombatDamage] ShieldApplyArmorMult
Powered=false                       ; boolean
AbsorbPercent=1.0                   ; floating point value
PassPercent=0.0                     ; floating point value
AbsorbOverDamage=false              ; boolean
Respawn=0.0                         ; floating point value, percents or absolute
Respawn.Rate=0.0                    ; floating point value, ingame minutes
Respawn.RestartInCombat=true        ; boolean
Respawn.RestartInCombatDelay=0      ; integer, game frames
SelfHealing=0.0                     ; floating point value, percents or absolute
SelfHealing.Rate=0.0                ; floating point value, ingame minutes
SelfHealing.RestartInCombat=true    ; boolean
SelfHealing.RestartInCombatDelay=0  ; integer, game frames
ReceivedDamage.Minimum=-2147483648  ; integer
ReceivedDamage.Maximum=2147483647   ; integer
ImmuneToBerserk=false               ; boolean
Pips=-1,-1,-1                       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Building=-1,-1,-1              ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Background=                    ; filename
Pips.Building.Empty=0               ; integer, PIPS.SHP frame
Pips.HideIfNoStrength=false         ; boolean

[SOMETECHNO]                        ; TechnoType
ShieldType=SOMESHIELDTYPE           ; ShieldType; none by default

[CombatDamage]
ShieldApplyArmorMult=false          ; boolean

[AudioVisual]
Shield.ConditionYellow=             ; floating point value, percents or absolute
Shield.ConditionRed=                ; floating point value, percents or absolute
Pips.Shield=-1,-1,-1                ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Building=-1,-1,-1       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Background=PIPBRD.SHP   ; filename
Pips.Shield.Building.Empty=0        ; integer, PIPS.SHP frame

[SOMEWARHEAD]                       ; WarheadType
Shield.Penetrate=false              ; boolean
Shield.AffectTypes=                 ; List of ShieldTypes
Shield.Penetrate.Types=             ; List of ShieldTypes
Shield.AbsorbPercent=               ; floating point value
Shield.PassPercent=                 ; floating point value
Shield.ReceivedDamage.Minimum=      ; integer
Shield.ReceivedDamage.Maximum=      ; integer
Shield.ReceivedDamage.MinMultiplier=1.0 ; floating point value
Shield.ReceivedDamage.MaxMultiplier=1.0 ; floating point value
```

Ein Techno erzeugt nur dann einen Schild, wenn der gebundene Eintrag aufgelöst wird und `Strength` über Null liegt; Die Punkte beginnen bei `min(InitialStrength, Strength)`.

## Schaden <a id="damage"></a>

Der von Phobos installierte Hook `0x701900+0x6` läuft am Eingang von `TechnoClass::ReceiveDamage` und läuft, bevor sich die Rüstung von gamemd teilt (`src/Ext/Techno/Hooks.ReceiveDamage.cpp`). VERAs Bühne befindet sich an der gleichen Stelle: `sim::shield::pre_receive_damage` läuft vor `combat::damage::receive_damage` und ersetzt den Empfängereingang durch seinen verbleibenden Schaden.

- Ein Schild absorbiert nur, solange er Punkte hat und online ist; Ein verzogenes Objekt, ein Nullpaket, ein `Immune`/`TypeImmune` Ziel und ein aktiver Eiserner Vorhang/Kraftschild lassen den Treffer unverändert. VERA hat keinen Ares `PenetratesIronCurtain`-Leser, daher blockiert jeder aktive Vorhang die Absorption.
- `Shield.Penetrate=yes` (vorbehaltlich `Shield.Penetrate.Types`) lässt den gesamten Treffer durch, ebenso wie ein psychedelischer Sprengkopf, es sei denn, der Schildtyp stellt `ImmuneToBerserk=yes` ein.
- Der Schaden des Schildes verwendet seine eigene Panzerung: `InheritArmorFromTechno` mit den erlaubten/unzulässigen Namenstoren, andernfalls ist der Typ `Armor=`. `ApplyArmorMult` dividiert zuerst durch den Rüstungsmultiplikator des Techno, wie es der native `GetCurrentArmorMultiplier`-Pfad tut, dann wendet der gemeinsame Sprengkopfkern Falloff und die Verse der Schildpanzerung an.
- `AbsorbPercent` erleidet Schaden durch den Schild; `PassPercent` bezieht sich auf die Gesundheit, gemessen am Rohwert des Empfängers (nicht am Schild-Rüstungs-Kernel). Beide Schilder verwenden diese Koeffizienten und passende Sprengkopfüberschreibungen.
- `ReceivedDamage.Minimum/Maximum` und die Sprengkopfmultiplikatoren klemmen das Schildpaket fest.
- Ein Paket, das die verbleibenden Punkte überschreitet, durchbricht den Schutzschild. Bei `AbsorbOverDamage` entfällt der Überschuss; andernfalls wird der über die Punkte hinausgehende Anteil des ursprünglichen Pakets wieder in Techno-Schaden umgewandelt.
- Ein negatives Paket heilt den Schild und stoppt bei vollen Punkten, ohne die Gesundheit zu beeinträchtigen.
- Bei echtem Schaden werden die Wiederherstellungstimer über `Respawn.RestartInCombat*` und `SelfHealing.RestartInCombat*` neu gestartet, unabhängig davon, ob der Schild ihn absorbiert hat oder nicht.

## Schildstange <a id="shield-bar"></a>

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` werden in `TechnoClass::DrawHealthBar` (`0x6F65D1` Gebäuden, `0x6F683C` Mobilgeräten) installiert und ausgeführt, bevor der Bestandszustand aufgefüllt wird. VERAs `ui_overlays` gibt die gleichen Befehle aus:

- Ein Gebäude zeichnet `num_pips` Schildpunkte am Anker der oberen Klammer abzüglich `(6,3)` und tritt um `(-4,+2)`; Gefüllte Pips verwenden den Schildrahmen, der Rest den leeren Rahmen (`Pips.Building.Empty`, Standard `0`).
- Ein Mobile zieht bis zu seinen 17 (8 für Infanterie) Punkte am Fuß der linken/oberen Klammer heran und tritt`+2`X. Ein ausgewähltes Objekt zeichnet auch den Schild`PIPBRD.SHP`Hintergrund bei`length+1`(`+length+1`mehr für Infanterie).
- `Pips`/`Pips.Building` Wählen Sie den grün/gelb/roten PIPS.SHP-Rahmen über die Schildzustandsschwellen aus; ein Eintrag, dessen X `-1` ist, fällt auf `[AudioVisual] Pips.Shield`/`Pips.Shield.Building` zurück, dann auf das native 16/5.
- `Pips.HideIfNoStrength`unterdrückt die Leiste eines gebrochenen Schildes und die gefüllte Zählung ist`round(hp / Strength * length)`festgeklemmt`[1,length]`während aktiv und`0`während offline.

Benutzerdefinierte `Pips.Background`-Namen und der Hintergrund pro Typ werden analysiert, die Zeichnung verwendet jedoch weiterhin den Standard-PIPBRD-Streifen. Das Laden des benutzerdefinierten Hintergrunds bleibt geöffnet.

## Erholung <a id="recovery"></a>

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` läuft von `TechnoClass_AI @ 0x6F9E50+0x5`. VERAs `sim::shield::tick` läuft an derselben Grenze nach dem zeitlichen Prolog der Kategorie in `sim::world::techno_ai`. Zeitstrahlbesuche unterbrechen die Wiederherstellung durch `ShieldClass::AI_Temporal`-Semantik; Die normale Wiederherstellung wird erst ausgeführt, nachdem das Objekt seine Techno-KI wieder aufnehmen kann.

Bei einem kaputten Schild zählt der Respawn-Timer herunter und stellt `Respawn` wieder her (Prozent von `Strength` bei -1..=1, andernfalls der wörtliche Betrag); Bei einem beschädigten Schild macht der Selbstheilungstimer dasselbe mit `SelfHealing`. Die Preise betragen `* 900` Frames. `Powered` Shields gehen offline, während ihr Gebäude keinen Strom hat. Durch das Offlineschalten oder einen temporalen Strahl wird der aktive Wiederherstellungstimer angehalten und an der Stelle fortgesetzt, an der er angehalten wurde. Ein Chronosphären-Warp unterdrückt die Wiederherstellung, während das Objekt bewegungsunfähig ist, aber sein Countdown läuft weiter, bis der Warp-In die KI wieder aufnimmt.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/phobos_shields.rs` — `[ShieldTypes]` Katalog-, Global- und Sprengkopf-Override-Lesevorgänge.
- `rules/native_processing.rs` – der geordnete Lesevorgang pro Durchgang, der bei den anderen Erweiterungskatalogen beibehalten wird.
- `rules/ruleset.rs` – unveränderliche Projektion, Konfigurations-Hash und die `ShieldType=`-Bindungen.
- `sim/shield.rs` – der einzige Besitzer von Schildpunkten und Wiederherstellungstimern.
- `sim/combat/world_receiver.rs` / `receiver_call.rs` – die Empfängervorstufe.
- `sim/world/world_spawn/construction.rs` — Erstellung beim Techno-Konstrukteur.
- `app/presentation/ui_overlays.rs` – der Befehle der Schildleiste; `render/selection_overlay.rs` liefert die PIPS/PIPBRD-Frames.
- `app/presentation/lighting.rs` – das Wort und die Intensität des Schildes `Tint.Color`/`Tint.Intensity` auf SHP-Körpern, Gebäudezeichnungen/Animationen und Voxelkörpern, für den Betrachter gegliedert, wie es `ApplyCustomTintValues` tut, und begrenzt durch `Tint.VisibleToHouses`.

Der Schildstatus wird gespeichert, unter `phobos-shield-v1` gehasht und bei einer Speicherung wird die Build-Fähigkeit aufgezeichnet. Ein Katalog ohne gebundenen Eintrag lässt das Objekt schutzlos zurück.

## Reste <a id="residuals"></a>

Diese Kette besitzt Schaden, Erholung, Break/Respawn-Status, die Schildleiste und die Schildtönung. Das folgende Phobos-Schutzschildverhalten ist noch nicht implementiert und bleibt offen:

- Benutzerdefinierte `Pips.Background`/Hintergrundnamen pro Typ: Es wird nur der Standard-PIPBRD-Streifen gezeichnet.
- Eine Gebäudeslot-Animation, deren Typ `ShouldUseCellDrawer=` fehlt, behält ihr Zellenlicht ohne den Schild `Tint.Intensity`; sein Farbwort trägt immer noch `Tint.Color`.
- `IsBrokenAndNonRespawning` schaltet die Leiste nur vom `Respawn=` des Schildtyps ab; Der Gefechtskopf-Timer-Modifikator `Respawn`, der ihn überschreiben kann, wird nicht gelesen.
- Ein negativer Treffer auf einem Schild entfernt nicht den Parasiten (`ShieldClass.cpp` `ParasiteEatingMe` Arm des Angreifers).
- `BreakAnim`, `HitAnim`, `HitFlash*`, `IdleAnim*`, `Respawn.Anim` und die `BreakWeapon`/`Respawn.Weapon` Detonationen: Es wird keine Animation oder Selbstfeuer erzeugt.
- `SelfHealing.EnabledBy` und `AllowTransfer`/`AllowTransfer.Convert` werden gelesen, aber nicht verbraucht.
- Typkonvertierungs-/Einsatzübertragungseffekte (`SyncShieldToAnother`, `ConvertCheck`) und die Effekte des Gefechtskopfes `Shield.Break`, `Shield.BreakAnim`, `Shield.BreakWeapon`, `Shield.HitAnim`, `Shield.SkipHitAnim`, `Shield.HitFlash`, `Shield.AttachTypes`/`RemoveTypes` werden nicht portiert.
- Ares EMP schaltet ein Schild noch nicht offline (`IsUnderEMP` in nativer Sprache); Nur die Gebäudekraft und die Warppfade sperren es.
- Der Schild-Rüstungs-Ersatz bei Zielen/Bedrohung (`CanBeTargeted`, `TechnoClass_ReplaceArmorWithShields` bei `0x70CF39`/`0x6F7D31`/`0x6FCB64`/ `0x708AEB`) wird nicht portiert; Akquisitionen und Bedrohungen zeigen immer noch die eigene Rüstung des Techno.

Diese verändern die absorbierten/wiederhergestellten Punkte nicht; Sie verändern das Aussehen, den Klang und die Reaktion des Schildes auf Typänderungen.
