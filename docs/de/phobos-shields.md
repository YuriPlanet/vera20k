---
layout: default
title: "Optionale Phobos-Schilde"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Schilde

Dieses Merkmal ist in jedem Build enthalten. Ein Spiel nutzt es, sobald seine Regeln, sein Modus oder seine Karte einen `[ShieldTypes]`-Eintrag, ein `ShieldType=` eines Techno-Typs oder einen anderen Schildschlüssel enthalten; bei ausgeschaltetem Phobos löst `ShieldType=` zu keinem Schild auf und es wird kein Schildstatus angelegt.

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
SelfHealing.EnabledBy=              ; Liste von BuildingTypes
AllowTransfer=true                  ; boolean, default attached
AllowTransfer.Convert=              ; boolean, falls back to AllowTransfer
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

Ein Techno erzeugt nur dann einen Schild, wenn der gebundene Eintrag aufgelöst wird und `Strength` über Null liegt; die Punkte beginnen bei `min(InitialStrength, Strength)`.

## Schaden

Der von Phobos installierte Hook `0x701900+0x6` läuft am Eingang von `TechnoClass::ReceiveDamage` und läuft, bevor sich die Rüstung von gamemd teilt (`src/Ext/Techno/Hooks.ReceiveDamage.cpp`). VERAs Bühne befindet sich an der gleichen Stelle: `sim::shield::pre_receive_damage` läuft vor `combat::damage::receive_damage` und ersetzt den Empfängereingang durch seinen verbleibenden Schaden.

- Ein Schild absorbiert nur, solange er Punkte hat und online ist; ein verzogenes Objekt, ein Nullpaket, ein `Immune`/`TypeImmune` Ziel und ein aktiver Eiserner Vorhang/Kraftschild lassen den Treffer unverändert. VERA verfügt über keinen Ares `PenetratesIronCurtain`-Leser, daher blockiert jeder aktive Vorhang die Absorption.
- `Shield.Penetrate=yes` (vorbehaltlich `Shield.Penetrate.Types`) lässt den gesamten Treffer durch, ebenso wie ein psychedelischer Sprengkopf, es sei denn, der Schildtyp stellt `ImmuneToBerserk=yes` ein.
- Der Schaden des Schildes verwendet seine eigene Panzerung: `InheritArmorFromTechno` mit den erlaubten/unzulässigen Namenstoren, ansonsten ist der Typ `Armor=`. `ApplyArmorMult` dividiert zuerst durch den Rüstungsmultiplikator des Techno, wie es der native `GetCurrentArmorMultiplier` Pfad tut, dann wendet der gemeinsame Sprengkopfkern Falloff und die Verse der Schildpanzerung an.
- `AbsorbPercent` erleidet Schaden durch den Schild; `PassPercent` bezieht sich auf die Gesundheit, gemessen am Rohwert des Empfängers (nicht am Schild-Rüstungs-Kernel). Beide Schilder verwenden diese Koeffizienten und passende Sprengkopfüberschreibungen.
- `ReceivedDamage.Minimum/Maximum` und die Sprengkopfmultiplikatoren klemmen das Schildpaket fest.
- Ein Paket, das die verbleibenden Punkte überschreitet, durchbricht den Schutzschild. Bei `AbsorbOverDamage` wird der Überschuss weggelassen; andernfalls wird der über die Punkte hinausgehende Anteil des ursprünglichen Pakets wieder in Techno-Schaden umgewandelt.
- Ein negatives Paket heilt den Schild und stoppt bei vollen Punkten, ohne die Gesundheit zu beeinträchtigen.
- Echter Schaden startet die Wiederherstellungstimer über `Respawn.RestartInCombat*` und `SelfHealing.RestartInCombat*` neu, unabhängig davon, ob der Schild ihn absorbiert hat oder nicht.
- Ein Treffer, der innerhalb der Punkte bleibt, spielt `HitAnim` (zuerst `Shield.HitAnim` des Gefechtskopfes, sonst den des Typs) und sendet, wenn Typ und Gefechtskopf `HitFlash` setzen, den Spotlight mit dem doppelten Schildschaden und den `HitFlash.Red/Green/Blue/Black`-Kanalsperren des Typs. `Black=yes` löscht alle drei Farbkanäle; ein `no` auf einem anderen Kanal löscht diesen. Ein Break spielt `BreakAnim`/`Shield.BreakAnim` und feuert `BreakWeapon`/`Shield.BreakWeapon` auf den Schildbesitzer.

## Schildstange

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` werden in `TechnoClass::DrawHealthBar` (`0x6F65D1` Gebäuden, `0x6F683C` Mobilgeräten) installiert und ausgeführt, bevor der Lagerzustand aufgefüllt wird. VERAs `ui_overlays` gibt die gleichen Befehle aus:

- Ein Gebäude zeichnet `num_pips` Schildspitzen am Anker der oberen Halterung abzüglich `(6,3)` und setzt `(-4,+2)` fort; Gefüllte Pips verwenden den Schildrahmen, der Rest den leeren Frame (`Pips.Building.Empty`, Standard `0`).
- Ein mobiles Objekt zieht bis zu seinen 17 (8 für Infanterie) Punkte am Fuß der linken/oberen Klammer heran und tritt `+2` X. Ein ausgewähltes Objekt zeichnet auch den Schildhintergrund `PIPBRD.SHP` bei `length+1` (`+length+1` mehr für Infanterie).
- `Pips`/`Pips.Building` Wählen Sie den grün/gelb/roten PIPS.SHP-Frames über die Abschirmungszustandsschwellen aus; ein Eintrag, dessen X `-1` ist, fällt auf `[AudioVisual] Pips.Shield`/`Pips.Shield.Building` zurück, dann auf das native 16/5.
- `Pips.HideIfNoStrength` unterdrückt die Leiste eines defekten Schildes und die gefüllte Zählung wird im aktiven Zustand auf `[1,length]` begrenzt (Grundlage `round(hp / Strength * length)`), im Offline-Zustand auf `0`.

Benutzerdefinierte `Pips.Background`-Namen, der Hintergrund pro Typ und
`Pips.Building.Empty` werden beim Start des Spiels geladen und von der
Schildleiste gezeichnet; ein fehlender Streifen fällt mit einer Warnung auf
den Standard-PIPBRD zurück.

## Erholung

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` läuft von `TechnoClass_AI @ 0x6F9E50+0x5`. VERAs `sim::shield::tick` läuft an derselben Grenze nach dem zeitlichen Prolog der Kategorie in `sim::world::techno_ai`. Zeitstrahlbesuche unterbrechen die Wiederherstellung durch `ShieldClass::AI_Temporal`-Semantik; die normale Wiederherstellung wird erst ausgeführt, nachdem das Objekt seine Techno-KI wieder aufnehmen kann.

Bei einem kaputten Schild zählt der Respawn-Timer herunter und stellt `Respawn` wieder her (Prozent von `Strength` bei -1..=1, andernfalls der wörtliche Betrag); bei einem beschädigten Schild macht der Selbstheilungstimer dasselbe mit `SelfHealing`. Die Preise betragen `* 900` Frames. `Powered` Shields gehen offline, während ihr Gebäude keinen Strom hat. Durch das Offlineschalten oder einen temporalen Strahl wird der aktive Wiederherstellungstimer angehalten und an der Stelle fortgesetzt, an der er angehalten wurde. Ein Chronosphären-Warp unterdrückt die Wiederherstellung, während das Objekt bewegungsunfähig ist, aber sein Countdown läuft weiter, bis der Warp-In die KI wieder aufnimmt.

Ein `Powered`-Schild geht auch offline, während das Techno deaktiviert oder
unter einem Ares-EMP ist (`IsUnderEMP`), wie `ShieldClass::OnlineCheck`.

`IdleAnim` hält eine angehängte Animation am Leben, solange der Schild online
ist und Punkte hat. Seine `Damageable`-Slots sind `IdleAnim`,
`IdleAnim.ConditionYellow` und `IdleAnim.ConditionRed`; `IdleAnimDamaged` und
seine beiden Zustandsüberschreibungen ersetzen sie, während das Techno selbst
im gelben Gesundheitsband ist. Rot gewinnt gegen Gelb, eine fehlende
Überschreibung fällt auf den Basiseintrag zurück, und die Auswahl nutzt das
eigene Gesundheitsverhältnis des Schildes. Die Animation wird neu erstellt,
wenn sich der gewählte Eintrag ändert (Gelbbandwechsel, Schaden, Erholung);
`RemainingIterations` ist `0xFF`. `IdleAnim.OfflineAction` und
`IdleAnim.TemporalAction` akzeptieren `none`, `hides`, `temporal`, `paused`
oder `pausedtemporal` (Standard `hides`): `hides` entfernt die Animation,
`paused` pausiert sie, `temporal` trägt die temporale Anhangspause. Das
Wiederherstellen der Stromversorgung löscht beide Zustände.

## Typkonvertierung

`ShieldClass::ConvertCheck` läuft, wenn dasselbe Objekt seinen Typ ändert. Ein
Schild, dessen alter Typ `AllowTransfer.Convert` erlaubt (Rückfall auf
`AllowTransfer.Get(Attached)`), überlebt mit unveränderten Punkten, Typ und
Timern. Andernfalls übernimmt der Schild, wenn das Ziel einen `ShieldType=`-Eintrag
hat, diesen, skaliert seine Punkte mit den beiden `Strength`-Werten und skaliert
oder startet den Wiederherstellungstimer neu. Ein Ziel ohne Schildeintrag parkt
den alten Schild ohne Wiederherstellung am Objekt; eine spätere Konvertierung
zu einem Typ mit Schild stellt ihn über dieselbe `AllowTransfer.Convert`-Entscheidung
wieder her (zum ursprünglichen Typ zurückgekehrt bleiben Punkte und Typ erhalten,
bei einem anderen Zielschildtyp wird der alte Typ behalten oder umgestellt und neu skaliert).
`Attached` ist wahr für einen durch `Shield.AttachTypes` angehängten Schild und
falsch für einen angeborenen `ShieldType=`; das ist die Standardantwort von
`AllowTransfer`.

`ShieldClass::SyncShieldToAnother` läuft zusätzlich bei `DeploysInto` und
`UndeploysInto`. Hat die empfangende Einheit oder das Gebäude einen
Schildeintrag, übernimmt sie Typ und vollständigen Zustand des Quellschilds;
`AllowTransfer` entscheidet anhand des `Attached`-Flags des bereits vorhandenen
Empfängerschilds (falsch, wenn der Empfänger noch keinen Schild hatte; das
`Attached` des Quellschilds wird erst danach übernommen), ob der Quelltyp
bleibt oder der Schild nach den obigen Regeln auf den eigenen `ShieldType` des
Ziels umgestellt wird. Ohne Schildeintrag parkt das Ziel den Quellschild, bis
eine spätere Konvertierung ihn wiederherstellt. Das Quellgebäude verliert
seinen Schild; die Quellenheit wird direkt danach deinitialisiert.

## Ziel- und Bedrohungsauswahl

`TechnoClass_ReplaceArmorWithShields` ist an vier Aufrufstellen installiert:
`TechnoClass_EvalThreatRating` (`0x70CF39`), `CanAutoTargetObject`
(`0x6F7D31`), `CanFire` (`0x6FCB64`) und `ShouldRetaliate` (`0x708AEB`). Jede
verwendet die Schildpanzerung des Ziels, wenn der Schild `IsActive` ist und
der Kandidatensprengkopf `CanBePenetrated` nicht erfüllt; andernfalls gilt die
eigene Panzerung des Techno. VERA wendet dieselbe Ersetzung in der
Greatest-Threat-Bewertung, der passiven Akquisition, der Auto-Target-
Kampfaufnahme, der Vergeltung und der Primär-/Sekundär-`Verses`-Wahl von
`CanFire` an.

Eine Waffe mit negativem Schaden behandelt ein Ziel mit voller Gesundheit, aber
aktivem, beschädigtem Schild in `GetFireError`, Cursor-Aktion und
Greatest-Threat-Auswahl als heilbar/reparierbar, wenn der gewählte
Sprengkopf diesen Schild nicht durchdringen kann. `Shield.Penetrate` (und ein
passendes `Shield.Penetrate.Types`) überspringt die Schildgesundheitsprüfung und
verwendet wieder das eigene Gesundheitsverhältnis des Techno.

## Wo VERA20K es besitzt

- `rules/phobos_shields.rs` — `[ShieldTypes]` Katalog-, Global- und Sprengkopf-Override-Lesevorgänge.
- `rules/native_processing.rs` – der geordnete Lesevorgang pro Durchgang, der bei den anderen Erweiterungskatalogen beibehalten wird.
- `rules/ruleset.rs` – unveränderliche Projektion, Konfigurations-Hash und die `ShieldType=`-Bindungen.
- `sim/shield.rs` – der einzige Besitzer von Schildpunkten und Wiederherstellungstimern.
- `sim/combat/world_receiver.rs` / `receiver_call.rs` – die Empfängervorstufe.
- `sim/world/world_spawn/construction.rs` – Kreation beim Techno-Konstrukteur.
- `app/presentation/ui_overlays.rs` – der Befehle der Schildleiste; `render/selection_overlay.rs` liefert die PIPS/PIPBRD-Frames.
- `app/presentation/lighting.rs` – das Schild `Tint.Color`/`Tint.Intensity` Wort und Intensität auf SHP-Grafiken, Gebäudezeichnungen/Animationen und Voxelmodellen, für den Betrachter gegliedert wie `ApplyCustomTintValues` und durch `Tint.VisibleToHouses` begrenzt.

Der Schildstatus wird gespeichert, wobei aktive Schilde unter `phobos-shield-v1` und geparkte Schilde unter `phobos-shield-saved-v1` gehasht werden; bei einer Speicherung wird die Build-Fähigkeit aufgezeichnet. Ein Katalog ohne gebundenen Eintrag lässt das Objekt schutzlos zurück.

## Reste

Diese Kette besitzt Schaden, Erholung, Break/Respawn-Status, die Schildleiste,
die Schildtönung, die Break/Hit/Respawn-Animationen und -Waffen, Idle-
Animationen, die `Shield.*`-Modifikatoren der Gefechtsköpfe, Typkonvertierung
und Deploy-Transfer. Diese Teile sind noch offen:

- `IdleAnim.DetachOnCloak`: VERAs `AnimType` liest dieses Flag nicht, daher
  behält ein getarntes Objekt seine Idle-Animation, wo Phobos sie entfernen
  würde.
- `AreAnimsHidden` hat keinen VERA-Erzeuger; noch kann kein externer Zustand
  die Idle-Animation verbergen.
- `SyncShieldToAnother` überträgt den Schildzustand, startet aber beim
  nächsten Schildbesuch des Ziels eine neue Idle-Animation, statt den
  angehängten `AnimClass`-Zeiger der Quelle mitzunehmen. Hatte das Ziel bereits
  einen Schild, verliert es dessen `AnimClass` ohne `KillAnim`; ein Quellgebäude,
  das über `clear_source_building_shield` abgelegt wird, hat dieselbe Lücke.
- `ShieldBroken`: Nimmt ein Schild Schaden auf und gibt einen nichtnegativen
  Rest zurück, löst VERA nicht Phobos' Attached-Tag-`TriggerEvent::ShieldBroken`
  aus; Trigger, die darauf hören, feuern nicht.
- `ResponseAttack`/`Nonprovocative`: Wenn ein Schild das ganze Paket absorbiert
  (`Shield.PassPercent=0`), löst VERA nicht Phobos' Gebäude- oder
  Erztransporter-Alarm aus, und `Nonprovocative` wird nicht gelesen.

Der Negativschaden-Parasitenzweig ist bereits upstream in VERA abgedeckt: Das
`FootClass::ReceiveDamage`-Präfix entfernt den Fresser bei jedem negativen
Paket, bevor die Schildstufe läuft, daher fügt der Phobos-Zweig
`ParasiteEatingMe` keine zweite Entfernung hinzu.

Diese ändern die absorbierten oder wiederhergestellten Punkte nicht; sie
ändern das Aussehen des Schildes und welche Rüstung die Zielprüfungen lesen.
