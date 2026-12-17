---
layout: default
title: "Kratos-Kompatibilität"
lang: de
---

# Kratos-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA20K startet eine Rust-native Portierung von [Kratos PP](https://github.com/ChrisLv-CN/KratosPP), der C++-Erweiterung für Yuri's Revenge. Wie Ares ist es in jedem Build enthalten, auch im Release-Build, und die Standardeinstellung „Auto“ aktiviert es, wenn die Daten eines Spiels dies erfordern.

## Der Kratos-Schalter

Kratos spielt in einem Spiel, dessen Regeln, Grafik, Modus oder Karte einen Schlüssel enthalten, den nur ein Kratos-Leser liest (`src/rules/kratos_switch.rs`). Der liegend schießende Leser verwendet das endgültige Infanteriebild nach Regel-, Modus- und Kartenüberschreibungen. Sein ART liest Reisen mit den verarbeiteten Regeln; die dedizierten AnimType-ART-Schlüssel (`Damage.InitDelay`, `Damage.KillByCreater`, `Warhead.PlayAnim`, `Weapon.AllowDamage`, `WakeAnimOnWater`, `ExpireAnimOnWater`) werden gelesen, wenn die ART-Registry installiert wird, und können Auto weiterhin einschalten; die Antwort wird einmal entschieden, wenn die Regeln projiziert und mit ihnen gespeichert werden, sodass ein Speichern, ein Wiederholen und jeder Spieler in einem Online-Spiel sie erneut aus denselben Dateien erreichen kann. Das Protokoll benennt den entscheidenden Schlüssel, z.B. `Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`, damit ein Modder sehen kann, warum.

Ein Schlüssel, den ein Original-, Ares- oder Phobos-Leser auch in diesem Abschnitt liest, schaltet Kratos nicht ein: Kratos-Leser analysieren mit diesen Lesern, wie es Phobos tut, und ein Schlüssel, bei dem zwei Erweiterungen gelesen werden, schaltet keinen von beiden ein. In den Retail-Daten ist kein Kratos-Schlüssel enthalten, sodass ein Retail-Spiel wie das Original gespielt wird.

`RuleSet::kratos()` ist die Antwortsimulation und Präsentation, die man lesen kann. Ein Kratos-Schlüssel, den noch kein portiertes Stück liest, schaltet den Schalter nicht ein, sodass das Hinzufügen eines Schlüssels allein nie ein Spiel ändert.

## Das Kratos-Setting

Kratos PP hat keinen Hauptschalter: Die Installation von `Kratos.dll` spielt es, einschließlich seiner Standardwerte. VERA hat keine DLL, daher folgt der Schalter den drei Ebenen von NPatch: dem Datenhauptschalter des Spiels `[General] Kratos=`, der Starteinstellung unten und der automatischen Schlüsselerkennung oben.

```ini
[General]
Kratos=yes
```

`[General] Kratos=` ist der Datenhauptschalter. `yes` spielt Kratos mit seinen Standardwerten, auch wenn kein Kratos-Schlüssel vorhanden ist; `no` hält sie ausgeschaltet, auch wenn einer vorhanden ist; fehlt er, entscheiden die Schlüssel. Der Schlüssel wird nur gelesen; sein bloßes Vorhandensein schaltet Kratos nie ein, und das Protokoll benennt ihn, wenn er entscheidet.

Die Seite „Erweiterungen“ des Optionsbildschirms enthält die Starteinstellung, `[VERA] Kratos=Auto|On|Off` in VERA.INI:

- **Auto**, die Standardeinstellung, lässt die Spieldaten entscheiden (die Tasten oben).
- **On** spielt Kratos in jedem Spiel, sodass ein Mod, der sich nur auf die Standardwerte von Kratos verlässt, wie z. B. das anfällige `Z=20`, sie erhält, ohne einen Schlüssel zu schreiben.
- **Aus** spielt keine: Eine Kratos-Taste schaltet nichts ein, daher liest sich ein Kratos-Mod wie das Originalspiel.

Ein Mod kann auch `[Extensions] Kratos=yes` in seinem `mod.ini` deklarieren. Das führt dazu, dass dieser Start Kratos spielt, als ob die Erweiterung ausgeliefert worden wäre; mit der Spielereinstellung „Aus“ lehnt VERA den Mod ab und sagt, wie man Kratos wieder einschaltet. Die Einstellung wird zu Beginn gelesen, wie die von Ares, und die Regeln, die ein Spiel lädt, enthalten sie, sodass ein Speichern, eine Wiedergabe und jeder Peer zur gleichen Antwort kommt.

## Liegend-Schussversatz

Kratos PP v0.2.4 ändert die Schnauze der Infanterie, deren endgültige Regeln `Fearless=no` verlassen. Verwenden Sie diese drei Tasten im ART-Bereich, der nach dem letzten `Image=` des Infanterietyps benannt ist. Jeder kann Auto aktivieren.

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

Die drei Zahlen sind Vorwärts-, Seiten- und Vertikalversätze in Leptonen. Im Stehen verwendet die Infanterie ihre benannte primäre oder sekundäre Feuerkoordinate. Im Liegen wird bei einer ausgelassenen Koordinate standardmäßig der entsprechende Stand-Offset mit der Höhe 20 verwendet. Der Elite-Rang wählt den Elite-Offset aus, selbst wenn die Einheit noch ihre normale Waffe verwendet.

Für die Elite-Sekundärwaffe lautet v0.2.4 `EliteSecondaryFireFLH` für beide Haltungen. Wenn Sie diesem Schlüssel eine explizite Höhe zuweisen, wird auch die Liegehöhe festgelegt. Wenn es weggelassen wird, verwendet der Liegend-Offset `SecondaryFireFLH` mit der Höhe 20. Das ähnlich benannte `EliteSecondaryCrawlingFLH` hat in dieser Version keine Auswirkung. Diese Regeln gelten nur für die Waffenplätze 0 und 1. [Upstream ART reader](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA löst den Versatz für jeden Schützen bei der Berechnung seines Projektils, seiner Mündungsanimation und seines positionierten Meldetons auf. Infanterieeinheiten, die sich einen Typ teilen, können unabhängig voneinander stehen und kriechen. [Upstream stance and rank selection](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)

## Reines Luftabwehrprojektil

`AAOnly=yes` auf einem `[ProjectileType]` Abschnitt (das Geschoss) verweigert jeden Schuss auf ein Ziel, das sich nicht in der Luft befindet:

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos führt die Prüfung an seinem `TechnoClass_CanFire` Haken durch (`0x6FC339`, dessen Ablehnung `0x6FCB7E` = ILLEGAL ergibt): Der Schuss stoppt, wenn das Ziel nicht in der Luft ist, das `LandTargeting` des Schützen nicht `1` ist (`Land_Not_OK`, das das Original an Land ablehnt) und das Projektil `AA=yes` hat. Ohne `AA=yes` macht der Schlüssel nichts, wie bei Kratos ([source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)).

VERA liest den Schlüssel in `ProjectileType::aa_only` ein und antwortet ihm in `sim::combat::fire_error`, neben den Phobos- und Ares-Zweigen desselben Hakens. Es handelt sich um ein Flag für einen Typ, den das Original bereits hat, sodass es sich im Reader dieses Typs und nicht in einem eigenen Modul befindet.

## Waffengeldtor

`NoMoneyNoTalk` auf einem `[WeaponType]` verhindert, dass der Schuss startet, bis das Schießhaus so viel Geld hat; ein negativer Wert lehnt ab, solange das Haus mehr als seine Größe enthält:

```ini
[GoldShell]
NoMoneyNoTalk=1000
```

`DontNeedMoney=yes` im selben Abschnitt überspringt den Test. Der Wert wird jedes Mal abgelesen, wenn der Schuss angefordert wird, sodass ein Haus, das das Geld verdient, beim nächsten Versuch feuern kann.

Kratos führt es in `TechnoStatus::CanFire_CheckWeapon` an seinem `TechnoClass::CanFire` Hook aus (`0x6FC339`, Ablehnung `0x6FCB7E` = ILLEGAL), und seine AE kann stattdessen den Wert liefern (`src/Ext/TechnoType/Status/CanFireCheck.cpp`). VERA liest die beiden Waffenschlüssel in `kratos_read` und beantwortet sie in `sim::combat::fire_error` neben den anderen Zweigen dieses Hakens. Ein Kratos-AttachEffect `NoMoneyNoTalk` liefert den Wert ebenfalls: Fehlt `NoMoneyNoTalk` an der Waffe selbst, wird das gefaltete AE-Maximum des Schützen verwendet.

## KI darf Freunde angreifen

`[CombatDamage] AllowAIAttackFriendlies=` (Boolean, Standard nein) verhindert, dass
`TechnoClass::AI_Update` eines Computerhauses ein Ziel gewaltsam entfernt, das einem Verbündeten
gehört. Es lässt Zielscans keine Verbündeten auswählen; es hält nur ein bereits ausgewähltes
verbündetes Ziel zugewiesen.

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos definiert den Wert auf `CombatDamageData` (`src/Ext/Common/CommonStatus.h`, Standard
false) und hakt `TechnoClass_Update_NotHuman_ClearTarget_Stand` bei `0x6FA45D` ein
(`src/Hooks/StandExtHook.cpp`). Bei aktivem Schalter springt die Steuerung nach `0x6FA472` und
überspringt das `Assign_Target(NULL)` am Ende des Computerhaus-Drops
(`0x006FA30C..0x006FA46C`). VERA liest den Schlüssel in `rules::kratos_ai_attack_friendlies`
(innerhalb `kratos_read`, sodass sein Vorhandensein Kratos im Auto-Modus einschaltet) und
überspringt den Drop in `world::techno_ai::allied_target_drop_step`. Die separate
Kratos-Stand-Bedingung am selben Hook wird nicht portiert.

## Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer

Kratos ändert das Verhalten von springenden Animationen, die auf Wasser landen, übernimmt deren
Schaden über `Explosion_Damage` und ändert die Erzeugung von VXL-Trümmern. `[CombatDamage]`
`AllowDamageIfDebrisHitWater=` und `AllowAnimDamageTakeOverByKratos=`, `[AudioVisual]`
`AllowMakeVoxelDebrisByKratos=` sowie die ART-Schlüssel `WakeAnimOnWater=`, `ExpireAnimOnWater=`,
`Weapon.AllowDamage=` und `Warhead.PlayAnim=` können Kratos im Auto-Modus einschalten; `Weapon=`
und `Damage.Delay=` teilen sich die Namen mit Ares und wählen Kratos nicht allein aus.

```ini
[CombatDamage]
AllowDamageIfDebrisHitWater=yes
AllowAnimDamageTakeOverByKratos=yes

[AudioVisual]
AllowMakeVoxelDebrisByKratos=yes

[MET]
WakeAnimOnWater=WAKE
ExpireAnimOnWater=SPLASH
Weapon=MYWEAPON
Weapon.AllowDamage=no
Warhead.PlayAnim=no
```

`AllowDamageIfDebrisHitWater=` (Standard ja) lässt eine auf Wasser landende Animation ihren Schaden
über `Explosion_Damage` ausüben (standardmäßig mit eigenem `Damage=` und `Warhead=` oder dem
`Weapon=`-Pfad unten), mit dem Haus der landenden Animation als Quelle und ohne Warhead-Aufleuchten.
Bei `no` wählt der Kratos-Wasserzweig weiterhin die Wasser- und Spritzanimationen unten, überspringt
aber die Schadensübernahme. `AllowAnimDamageTakeOverByKratos=` (Standard ja) steuert die
`Explosion_Damage`-Übernahme: Der Wasser-Hook (`0x423CD5`) ruft sie nur auf, wenn dieser Schalter
und `AllowDamageIfDebrisHitWater=` aktiv sind; der Trockenlandungs-Hook (`0x423E7B`) prüft nur diesen
Schalter und behält sonst den originalen Schadenspfad. Ist einer der Schalter aus, werden Wasser-Wake
und Spritzanimation trotzdem erzeugt. Ist Phobos aktiv, läuft dessen Wasser-Hook zuerst (`0x423CC7`
überspringt Kratos' `0x423CD5`); die Kratos-Wassereinstellungen sind dann unwirksam. Upstream
übernehmen dort die Phobos-`AnimType`-Wasserschlüssel (`ExplodeOnWater=`, `WakeAnim=`,
`SplashAnims=`, `SplashAnims.PickRandom=`), aber VERA portiert derzeit nur die gleichnamigen
`VoxelAnimType`-Schlüssel und nicht den Phobos-`AnimType`/`AnimClass`-Wasserpfad; mit Phobos
aktiv fällt VERA daher auf das originale Wasserverhalten zurück. Dies ist ein bekannter Restbefund.

`WakeAnimOnWater=` und `ExpireAnimOnWater=` stehen im ART-Abschnitt eines `[AnimType]`.
`none` oder ein leerer Wert stellt die Original-Rückfallwerte her (`[General] Wake=` und den
entsprechenden Eintrag aus `[CombatDamage] SplashList=`); ein unbekannter Animationsname
spielt nichts ab und fällt nicht zurück. Kratos spielt die Wasseranimation auch bei
`IsMeteor=yes` und überträgt beiden erzeugten Animationen das Haus der landenden Animation;
die Spritzanimation wird um 3 Leptonen angehoben. Die Schlüssel schalten Kratos im Auto-Modus
schon über die ART allein ein.

Kratos' Hook `0x469C46` (wenn Phobos aus ist) verleiht der von `AnimList=`/`SplashList=`
eines Warheads gewählten Animation ihre Zuordnung: `Owner=` stammt aus dem erhaltenen
Feuerhaus des Geschosses; ist die feuernde Einheit bei der Detonation noch am Leben, wird sie
zusätzlich als `pCreater` der Animation gespeichert. Ein landendes `Explosion_Damage` reicht
diesen noch lebenden `pCreater` als Angreiferobjekt an den Flächenschaden oder das
`Weapon=`-Geschoss weiter (ein toter `pCreater` wird wie bei Kratos' `IsDead` verworfen); ist
der Schütze gestorben, das Geschoss hat aber sein Feuerhaus behalten, behält die Animation
weiterhin ihr Besitzerhaus.

`Explosion_Damage` liest die ART-Schlüssel `Damage=` und `Warhead=` und unterstützt Kratos'
`Weapon=`, `Weapon.AllowDamage=` und `Warhead.PlayAnim=`:

- `Weapon=` sucht eine **bereits registrierte** Waffe über `WeaponTypeClass::Find`; es legt keinen
  neuen Waffentyp an. Fehlt die Waffe, `Warhead=` oder `Projectile=`, wird eine Warnung geschrieben
  und ohne Rückfall auf den `Warhead=`-Zweig der Animation zurückgekehrt.
- Standardmäßig stammt der Schaden aus `Damage=` der Animation; `Weapon.AllowDamage=yes` verwendet
  stattdessen `Damage=` der Waffe. Bei Anfangsschaden 0 wird sofort zurückgekehrt, sofern
  `Weapon.AllowDamage=` nicht aktiv ist. Der Waffenpfad detoniert einmal mit dem Haus der landenden
  Animation als Quelle und dem noch lebenden `pCreater` als Angreiferobjekt (`Bright` ist das
  Landungsaufleuchten oder `Bright` der Waffe) und führt den Flächenschadenszweig der Animation nicht
  aus.
- Ohne `Weapon=` wirken `Warhead=` und Schaden der Animation als Flächenschaden mit dem Haus der
  landenden Animation als Quelle und dem noch lebenden `pCreater` als Angreiferobjekt; das
  Warhead-Aufleuchten ist bei Wasserlandungen aus und auf trockenem Land an.
  `Warhead.PlayAnim=yes` wählt und erzeugt anschließend die Warhead-Animation über
  `SelectDamageAnimation`; diese Animation hat kein Besitzerhaus.

`AllowMakeVoxelDebrisByKratos=` (Standard ja) lässt Kratos' `PlayExpandDebirs` die VXL-Trümmer
für sterbende Technos (`0x702299`-Hook) und Warhead-Explosionen (`0x469D5C`-Hook, nur wenn der
Warhead `DebrisTypes=` besitzt) übernehmen. Das Trümmerbudget ist das inklusive
`RandomRanged(MinDebris, MaxDebris)`, mit einem auf 0 geklemmten negativen Minimum und einem
auf das Minimum erhöhten Maximum, das kleiner als dieses ist. `DebrisTypes[i]` und
`DebrisMaximums[i]` werden bis zur kürzeren Liste gepaart:

- Summieren sich die rohen Maxima höchstens zum Budget, werden zuerst alle typisierten Stücke
  erzeugt (ein negatives Maximum erzeugt null) und der Rest ist `Budget - rohe Maxima-Summe`, der
  gleichmäßig aus `[General] MetallicDebris=` gezogen wird; jede Metallanimation gehört dem
  sterbenden oder feuernden Haus; ein negatives Maximum vergrößert daher den Metallrest;
- Summieren sich die rohen Maxima über das Budget, wählt jedes Stück einen Typ mit seinem
  `DebrisMaximums[i]`-Wert als Gewicht (ein nichtpositiver Wert hat Gewicht eins); beim ersten
  Treffer eines Eintrags wird immer ein Stück erzeugt, auch wenn seine Obergrenze null oder negativ
  ist; weitere Treffer erzeugen bis zur rohen Obergrenze, und ein erschöpfter Treffer wiederholt
  denselben Slot.

Der Techno-Hook kehrt mit demselben Budget in den SHP-Trümmerzweig des Spiels zurück, sodass
ein Typ mit `DebrisAnims=` diese Animationen weiterhin abspielt. Der Warhead-Pfad übernimmt die
Geschoss-Trümmer nur bei deaktiviertem Phobos und nicht leerem `DebrisTypes=`; sonst läuft der
Phobos- bzw. Originalzweig. Bei aktivem Phobos überspringt dessen `0x469D1A`-Warhead-Hook den
Originalblock mit Kratos' `0x469D5C`-Hook; sterbende Technos betreten Kratos weiterhin am
gemeinsamen `0x702299`-Hook (nach Phobos' Transport-Gate). Quelle:
[AnimExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/AnimExtHook.cpp),
[AnimStatus.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimStatus.cpp),
[AnimDamageData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimDamageData.h),
[ExpandAnimsManager.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Common/ExpandAnimsManager.cpp),
[TechnoExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/TechnoExtHook.cpp) und
[BulletExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/BulletExtHook.cpp).

RESTBEFUND: Die SHP-Trümmer-Besitzer-Hooks von Kratos (`0x7024B0`, `0x70256C`, `0x469EB4`) sind nicht portiert,
sodass originale SHP-Trümmer kein Besitzerhaus erhalten; portiert sind die
Animations-Besitzer-Hooks `0x423991` (BounceAnim), `0x423E75` (ExpireAnim), `0x423F8C` (Spawns),
`0x4242E1` (TrailerAnim) und `0x469C46` (Owner und `pCreater` der Warhead-Animation). Eine
fehlerhafte Liste, deren positive Maxima das Budget nicht decken können, bricht nach begrenzten
Wiederholungen ab, statt endlos zu laufen; auch der durch negative Maxima verursachte
Metall-Überlauf hat eine feste Obergrenze.

## AttachEffectTypes

Kratos AttachEffectTypes hat keine eigene Typenregistrierung: Jeder Rules-Abschnitt mit einer
`Duration` ungleich null und Effektschlüsseln kann eine AttachEffect-Definition sein. VERA liest
die Kernfelder in `src/rules/kratos_attach_effect.rs` nach `AttachEffectData.h`, `EffectData.h`
und `AttachEffectScript.cpp` (`Duration`, `HoldDuration`, `Delay`, `RandomDelay`, `InitialDelay`,
`InitialRandomDelay`, `Next`, `Group`, `Cumulative`, `MaxStack`, `ResetDurationOnReapply`,
`AttachWithOutTypes`, `AttachOnceInTechnoType`, `Inheritable`/`DiscardOnTransform` und weitere)
und pflegt Instanzliste, Verzögerungen, Lebensdauer, Gruppen und den gefalteten Status-Cache
jeder Entität in `src/sim/kratos_attach_effect.rs`.

Anbringungsquellen:

- `[TechnoType]` `AttachEffectTypes=` und `AttachEffectTypeN`-Gruppen werden beim ersten
  Kratos-Frame einmalig ausgesät;
- Warhead `AttachEffectTypes=`, `AttachToSource=`, `GetEffectTypes=`,
  `CellSpread.MaxAttachTechno=`, `AffectShooter=` und `AffectInAir=` laufen am
  `MapClass::DamageArea`-Hook (`0x489280`) in Entfernungsreihenfolge;
- Waffe `Feedback.AttachEffects=` / `Feedback.AttachChances=` /
  `Feedback.AttachToTransporter=` geben beim Feuern Effekte an den Schützen oder dessen
  Transporter zurück;
- `Status.RangeCell`/`RangeMultiplier` addieren sich zur Reichweitenberechnung von
  `In_WeaponRange`/`In_Range`.

Verdrahtete Effekt-/Statusmodule: `Status.FirepowerMultiplier`, `ArmorMultiplier`,
`SpeedMultiplier`, `ROFMultiplier`, `RangeMultiplier`, `RangeCell`, `Cloakable`,
`ForceDecloak`; `Weapon.Disable`; `NoMoneyNoTalk`-Lieferung; `Freeze.Enable`; `DamageSelf`
(`Damage`, `ROF`, `Warhead`, `IgnoreArmor`, `FirepowerMultiplier`, `Peaceful`,
`TriggeredTimes`); `DestroySelf` (`Delay`, `Peaceful`, `InTransport`); `Immune`
(`AntiWarheads`, `AcceptWarheads`, `Radiation`, `Poison`, `PsionicWeapons`, `EMP` sowie
`MindControl`/`Berserk`, `Psychic`, `Chrono`, `EMP` und Parasit-Immunitätsprüfungen; `AntiWarheads`/`AcceptWarheads` sowie `Temporal`/`IsLocomotor`-Immunität des Ziels verweigern außerdem in `CanFire` Zielerfassung und Schuss — die
Immunitätspartikel für „keine Wirkung auf derselben Seite wie der Schütze" fehlen noch);
das übergeordnete Aktivierungsband für Gesundheitsprozente (`ActiveWhenHealthPercent`/
`DeactiveWhenHealthPercent` pausieren/fortsetzen und überspringen die Statusfaltung);
`Transform` (`Transform.Type` wechselt den Einheitentyp während der Laufzeit und stellt den
Originaltyp bei Ende/Tod wieder her); `Counter`/`CountTrigger`
(`Mark`, `Num`/`Max`/`Min`, `RemoveWhenNums`, `ReactionMode`/`Reaction.*`-Schild und
Trefferpunkt-Verbrauch im Schadensempfänger); `Stack` (`Watch`, `WatchMission`,
`Level`/`Condition`, Anhängen/Quell-Abruf und Entfernen); `Ammo`/`AmmoTrigger` (`Num`/`NumType`/
`NumFromSource`, `Action`, `ResetNum`, `RemoveWhenNums`, Trefferreaktion); `Copy` (`From`,
`Watch`, `AttachTo`, `AttachFrom`, `Cut`, `Delay`, `TriggeredTimes`) und `Trace`
(Watch-Filter, Anhanglisten, Ziel-/Quell-/Initialquell-Entfernung, `AttachTo`/`AttachFrom`,
`Delay`, `TriggeredTimes`); `Vampire` (Heilung des Angreifers nach echtem Schaden mit
Chance/Filter/`TriggeredTimes`), `BodySpin` (`Speed`, `SweepPeriod` Rumpf-Drehung),
`DamageReaction` (`Evasion`/`Reduce`/`Fortitude`/`Prevent` mit Chance, Verzögerung,
`TriggeredTimes`, ausgelösten AE-Anhängen und `Anim`/`AnimFLH`/`AnimDelay`-Antwortanimationen) und `DamageControl` (prioritätsgeordnete
Add/Mul-Ausweichen- und Reduce/Fortitude-Segmente, Prevent mit Regroup, Frame-Zähler,
ausgelöste AE-Anhänge und `Anim`/`AnimFLH`/`AnimDelay`-Antwortanimationen) vor Rüstung/Verses; `Revenge` (`DamageSelfPercent`,
`DamageEnemyPercent`, `DamageSourcePercent`, `Realtime`/Todesende, `FromSource`/`ToSource`,
`ActiveOnce`, Chance-/Warhead-Filter, ausgelöste AE am Racheziel und `WeaponIndex` bzw.
benutzerdefinierte Waffenliste `Types`, die am Schadensende über einen Follow-up auf das
Racheziel feuern) bei echtem Schaden;
`TurretSpin` (`Speed`/`SweepPeriod` Turm-Drehung) und `Broadcast` (`Rate`-getakteter
Bereichsscan mit `Types`/`GetTypes`, Filtern, Entfernungssortierung und `MaxAttachTechno`);
`Teleport` (`MoveTo`/`Offset` als ausrichtungsrelative FLH, `RangeMin`/`RangeMax`,
`Distance`, `Delay`, `ClearTarget` und `TriggeredTimes` versetzen den Host), `Scatter`
(erster Frame wandelt `MoveToFLH` in eine Zielzelle um, danach Scatter-Follow-up),
`BlackHole` (frame-weiser `Range`/Elite-`EliteRange`/Filter-/Entfernungsscan zieht Nicht-Host-Einheiten mit
`CaptureSpeed`, `FullAirspace`/`ClearTarget` zum Host), `GiftBox` (spawnt beim Host-Tod oder beim
Absinken der Gesundheit auf `OpenWhenHealthPercent` nach `Delay`/`RandomDelay` Geschenke über
`Types`/`RandomType`/Gewichte, `Chances`, `Nums`, `Dynamic`/`DynamicFromSource`, mit
`OnlyOpenWhenMarks`, Elite-`EliteTypes`-Wechsel mit Neuberechnung der Verzögerung, `RandomRange`-Zufallszellen und
erzwungene Host-Zelle bei `RandomRange<=0`, `Remove`/`Explodes`-Aufräumen,
`HealthNumber`/`InheritHealthNumber`/`IsTransform`-Gesundheitsvererbung und Transformationszwang,
`InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE` (inklusive `RemoveEffects` und Übernahme überlebender AE),
`ForceMission`, `InheritTarget` (übernimmt Ziel und Mission, wenn angreifbar), `RealCoords` (Abwurf an Host-Koordinaten, also der Fundamentmitte eines Gebäudes), `RandomToEmptyCell`/`EmptyCell`-Belegungsprüfung mit Rückfall auf die Host-Zelle ohne freie Kandidaten, Streuen ohne Ziel sowie Auswahlübernahme vom Host);
`Host` (nutzt denselben Spawn-Pfad und erzwingt `Remove=no`, `Destroy=no`, `EmptyCell=yes`,
Standard-`RandomRange=1` und deaktiviert Passagier-/ROF-/Munitions-/AE-Vererbung gemäß `HostData`),
`DestroyAnim` (spielt beim Host-Tod die konfigurierte `Types`/`Random`-Animation) und
`AttackBeacon` (`Rate`/`TriggeredTimes`-getakteter Scan nach wartenden/Wach-Einheiten in Reichweite;
Basis- oder `EliteData`-`Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell`
und Gesamt-`Count` begrenzen die Rekrutierung auf Host bzw. Host-Zelle, markiert rekrutierte Einheiten mit `AttackBeaconRecruited` und löscht ihr erzwungenes Ziel nach ihrem nächsten Schuss, standardmäßig nur
das eigene Haus und bei zivilen Hosts deaktiviert; nutzt 3D-Lepton-Entfernung mit 0,5-facher Skalierung
für Luftfahrzeuge und filtert Kandidaten über `SelectWeapon` + Warhead-Rüstungs-Multiplikator + `GetFireError`-`CanAttack`) und `Animation` (spielt beim Start
`ActiveAnim`, hält `IdleAnim` am Host und entfernt sie beim Ende synchron, danach
`DoneAnim`; Slot-`Offset` dreht mit der Körperausrichtung des Hosts, `IsOnWorld` bindet ihn an die Weltachsen, und `IsOnTurret` addiert den Art-`TurretOffset` und dreht mit der Turmausrichtung; `Anim.Idle.RemoveInCloak` (standardmäßig aktiv) beendet die Leerlaufanimation, während der Host getarnt ist oder übergeht, und erzeugt sie bei Sichtbarkeit neu; `Anim.Idle.TranslucentInCloak` (mit `RemoveInCloak=no`) macht die Leerlaufanimation bei Tarnung halbtransparent und stellt sie beim Enttarnen wieder her; `Anim.Idle.Visibility` filtert sie für den lokalen Beobachter nach `OWNER`/`ALLIES`/`ENEMIES`/`NONE`), `DamageSelf.WarheadAnim`
(spielt bei jedem Auslösen die Einschlaganimation des Warheads) und
`DamageSelf.Decloak` (ohne es verliert ein getarnter Host direkt Gesundheit statt
`ReceiveDamage` zu durchlaufen, außer der Treffer ist tödlich; mit ihm normaler
Receiver), `DamageSelf`/`BlackHole`-`Powered`/`DeactiveWhenCivilian`-Gates (`BlackHole` erhöht
den Cooldown vor der Zivilistenprüfung wie im Upstream), Basis-`Dynamic`/`DynamicFromSource`,
das für `GiftBox`/`Host` sowohl die Basis- als auch die Eliteliste füllt (`EliteTypes` wird
überschrieben), `Feedback`-`DeactiveWhenCivilian`-Filter für Schützen der Zivilistenseite, und `FireSuper` (löst nach einem erfolgreichen Schuss konfigurierte Superwaffen
über Basis- oder Elite-`WeaponIndex`, `Reload`, `ToTarget`, Elite-`EliteTypes`/`EliteChances`/`EliteRealLaunch`,
`Chances`, `RealLaunch`, `TriggeredTimes` und Zivilisten-Gate aus; bei nicht-`RealLaunch`
wird vor dem Stock-`Launch` zwangsweise aufgeladen), `AutoWeapon` (bei gesetztem `WeaponIndex` den eigenen Waffenslot des Schützen, sonst Auswahl aus `Types`/Elite-`EliteTypes` mit `RandomTypesNum`/`RandomWeights`, feuert über `AttachFire::FireCustomWeapon`; `FireToTarget=yes` nutzt das aktuelle Hostziel, während das Standard-`FireToTarget=no` auf ein Punkt-Scheinziel an der exakten aus `TargetFLH` abgeleiteten Weltkoordinate feuert (nicht das Zellzentrum; überschrieben von `FireFLH + MoveTo` bei nicht-Null-`MoveTo`), und Reichweite, Zielen und Aufschlag nutzen dieses eigenständige Punktziel; `FireFLH` (Elite-`EliteFireFLH`) ersetzt den benutzerdefinierten Abschusspunkt über Kratos' `AttachFire`-FLH-Koordinatenauflösung — Gebäude drehen nur per `PrimaryFacing`, andere Einheiten setzen Lokomotor-Matrix, ART-`TurretOffset` und Turm-minus-Rumpf-Winkel zusammen; `IsOnTarget=yes` dreht diese FLH entsprechend der Schütze-zu-Ziel-Richtung um die Zielkoordinate (Elite-`EliteTargetFLH`/`EliteMoveTo` überschreiben die Ziel-FLH); `LaunchFromProjectile=yes` nutzt bei einem per Warhead mit nicht-leerer Detonationskoordinate angehängten AE diese Warhead-Position als Abschusspunkt und überspringt die FLH-Auflösung (die Instanz speichert `FromWarhead`/`WarheadLocation`); `IsAttackerMark=yes` wechselt den Schützen je nach `ReceiverAttack` zwischen Host-schießt-auf-Quelle und Quelle-schießt-auf-Host und beendet den AE, wenn die Quelle stirbt; `ReceiverOwnBullet=no` schreibt den Schuss dem Haus der AE-Quelle statt dem des Schützen zu, und `AttackFromSpawnOwner=yes` ersetzt dieses Angreiferhaus durch ein lebendes SpawnOwner-Haus, wenn das angreifende Objekt eines besitzt; hält einen ROF-Timer pro AE und Waffen-ID und beendet nach einem Schuss bei `FireOnce`), `ExtraFire` (feuert bei jedem erfolgreichen Host-Schuss die konfigurierten Zusatzwaffen aus `ExtraFire.Primary`/`Secondary` bzw. der `ExtraFire.WeaponN`-Slotzuordnung bei `WeaponCount>0`, einschließlich Elite-`ElitePrimary`/`EliteSecondary`/`EliteWeaponN`; hält einen ROF-Timer pro Instanz und Waffe gemäß `AttachFire.UseROF`/`CheckROF` und beachtet `AttachFire.CheckRange`, `AttachFire.OnlyFireInTransport`, `AttachFire.UseAlternateFLH` sowie `AttachFire.Feedback` (Ziel ist der Host selbst); benutzerdefiniertes Feuer prüft vor dem Schuss die `AttachFireData`-Zielgates (`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`, `OnlyFireWhenHP`/`OnlyFireWhenTargetHP`, `AffectTerrain`/`AffectCell`, `AffectTypes`/`NotAffectTypes`, Kategorie-/Haus-/Markierungsfilter), und `CheckRange` addiert den `AirRangeBonus` des Schützen gegen Luftziele; benutzerdefinierte Schüsse laufen über `AttachFire::FireCustomWeapon` und überspringen `TechnoClass::Fire`, sodass sie `ExtraFire` nicht erneut auslösen; `ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` ersetzen den benutzerdefinierten Abschusspunkt mit denselben Slot-Regeln, und `PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` drehen diese FLH entsprechend der Schütze-zu-Ziel-Richtung um das Ziel, `PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` belassen sie auf der Rumpfrichtung und überspringen `TurretOffset` sowie den Turmwinkel (`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`), wobei bei `WeaponCount>0` nur eine konfigurierte `WeaponNFLH` verwendet wird; die FLH-Daten folgen Upstream: eine aktivierte Basis-FLH initialisiert Basis und Elite zugleich (Elite überschreibt danach Elite), und eine deaktivierte Regel-FLH fällt auf die ART-Schlüssel `ExtraFire.*FLH` von `WhoIsShooter(pTechno)`, dem äußersten Transport, zurück; bei `UseAlternateFLH=yes` ersetzt ein eingeschiffter Host die ART-`AlternateFLH0..4` des Transporttyps gemäß seiner 1-basierten `Passengers.IndexOf`-Position 1–5, während `OnTarget` den ursprünglich gewählten FLH-Modus beibehält; `AttachFire.RadialFire`/`RadialAngle`/`RadialZ` fächern alle `Burst`-Schüsse benutzerdefinierter Waffen über `RadialFire::GetBulletVelocity` um die Schussrichtung auf (`RadialZ` fügt die vertikale Neigung hinzu), und ohne `SimulateBurst` werden alle `Burst`-Schüsse im selben Frame abgefeuert; mit `SimulateBurst` wird eine benutzerdefinierte Waffe mit `Burst>1` über `AttachFire.SimulateBurstDelay` eingereiht und schrittweise freigegeben, mit `SimulateBurstMode` 0/1/2/3 samt FLH-Y-Spiegelung (Modus 3 feuert pro Schritt ein gespiegeltes Paar) und erneuter Prüfung von Schütze/Ziel/Reichweite/AA vor jeder Freigabe), `OverrideWeapon` (ersetzt die abgefeuerte Waffe auf den echten Fire- und `Fire_Death_Weapon`-Pfaden des Hosts durch die `Types` des letzten aktiven AE, wählt bei mehreren Kandidaten per `Weights` mit den inklusiven `MakeTargetPad`/`Hit`-Regeln, beachtet `Index`-Slot-Filter, `Chance`, Elite-`EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance`-Überschreibungen sowie das `UseToDeathWeapon`-Gate nur für Todeswaffen; `AttachFire::FireCustomWeapon`-Waffen umgehen `TechnoClass::Fire` und werden nicht ersetzt), `Broadcast` (wählt Basis-/Elite-Daten nach
Veteranenstufe des Hosts mit Strom-Aus-/Zivilisten-Gate) und `Deselect` (hebt die Host-Auswahl auf und
verweigert Auswahlzulassung, solange aktiv) und `Paintball` (faltet den aktiven
Zustand mit `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier`
und Quellhaus; SHP- und VXL-Hauptzeichnung überschreiben damit das RGB565-Farbwort
und skalieren die Helligkeit über `GetBright`, sofern nicht Berserk oder
Eiserner Vorhang/unverwundbar; `IsHouseColor` bevorzugt die Laserfarbe des
Quellhauses und fällt sonst auf das Besitzerhaus zurück). Die Anhänge-Vorbedingungen implementieren `PenetratesIronCurtain` (verweigert
das Anhängen an ein Ziel mit aktivem Eisenem Vorhang/Unverwundbarkeit, sofern nicht gesetzt)
sowie `AttachNeedMoney`/`ReceiverNeedMoney` (beide lesen das verfügbare Geld des
Quellhauses: positive Schwellen verlangen mindestens diesen Betrag, negative verweigern
Geld oberhalb des Absolutwerts); `Stand` (erzeugt die Stand-Einheit aus `Stand.Type` im
AE-Quellhaus am `Stand.Offset`-FLH-Offset, gedreht um `Stand.Direction` in 16teln, folgt
jeden Frame der Live-Position und Ausrichtung des Hosts mit `LockDirection`/`FreeDirection`,
gleicht das Haus über `SameHouse` ab, sofern `ReceiverOwn` oder `IsVirtualTurret` gesetzt
ist, unterstützt `SameAmmo` und `PromoteFromMaster`/`PromoteFromSpawnOwner`, gleicht
`ForceAttackMaster`, `AttackSource`, `SameTarget`/`SameLoseTarget`, die `Targeting`-LAND/AIR-
Gates und die `MobileFire`-Stopp-/Wachmissionen ab, teilt eingehenden Schaden bzw. Reparatur per
`DamageFromMaster`/`DamageToMaster` (`AllowShareRepair`) auf, setzt eingehenden Schaden bei einem
`Immune`-Stand auf null und liest Warhead `IgnoreStandShareDamage`, um die Aufteilung zu
überspringen, zieht bei einem `UseMasterAmmo`-Stand-Schuss eine Runde vom Master ab und
startet dessen Nachladeuhr neu, verweigert die Auswahl eines `VirtualUnit`-Stands, leitet
die Auswahl mit `SelectToMaster` an den Master um, leitet die Kill-Erfahrung eines Stands mit
`ExperienceToMaster` anteilig an den trainierbaren Master um (und überspringt dessen native
Eigenauszeichnung) und bei gespawntem Master mit `ExperienceToSpawnOwner` diese Erfahrung sowie
den Kugelbesitz der Todeswaffe an den lebenden Spawn-Owner; die `Guard`/`Stop`-Befehle des Masters werden an lebende, nicht ausgewählte Stände derselben Haustruppe weitergeleitet (`Guard` erteilt AreaGuard auf der eigenen aktuellen Zelle des Stands, `Stop` erteilt IDLE); hängt `AttachEffects`/
`AttachEffectsFromMaster`/`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner` an,
entfernt den Stand bei Effektende oder Pause, explodiert oder verschwindet beim Host-Tod
gemäß `ExplodesWithMaster` und lässt ihn beim Detonieren eines `MissileSpawn=yes`-Raketenmasters
sofort verschwinden (explodiert, wenn `ExplodesWithMaster=no` und `Explodes`/`ExplodesWithRocket`
aktiv ist, sonst friedlich); `Stand.SameTilter` kopiert die um die Blickrichtungsdifferenz
gedrehte Host-Neigung und löscht die Eigenwinkelgeschwindigkeiten des Stands,
`Stand.StickOnFloor` setzt einen Nicht-Jumpjet-Stand auf den Boden seiner eigenen Zelle,
solange der Host am Boden ist, `Stand.RemoveAtSinking` entfernt den Stand beim Sinken des
Hosts, und ein sinkender oder abstürzender Host leert das Ziel des Stands und versetzt ihn
in Sleep; `SameMoving` (denselben Ast nimmt auch `IsTrain`) richtet die Fahrzeugausrichtung
eines Nicht-Zug-Stands an der aktuellen Ausrichtung des bewegten Hosts aus, sobald sich
dessen Ankerposition geändert hat, erhöht alle `WalkRate` Frames dessen
Körperanimationszähler, setzt `StandIsMoving` sowie das Walk-`IsReallyMoving`- bzw.
Mech-`IsMoving`-Byte und löscht diese Flags beim Anhalten des Hosts; die SHP-Fahrzeugzeichnung
liest `StandIsMoving` und umgeht damit die Bewegungsprüfung; Gebäude- und Nicht-Gebäude-Stände führen `UpdatePlacement(Remove)` beim Erzeugen und jedem Sync aus, um die Zellbelegungslisten zu verlassen (Gebäude-Stände nutzen die Gebäude-`Mark(REMOVE)`-Transaktion, um jede Zelle eines mehrzelligen Fundaments freizugeben; keine Zellbelegung, Blockierung oder zellbasierte Zielerfassung/Splash), und `Stand.SamePassengers` bleibt wie der auskommentierte Upstream-Block ohne Wirkung; `Stand.Offset` nutzt dieselben `IsOnWorld`/`IsOnTurret`-
Drehungsregeln); `Stand.ZOffset` ersetzt den Ground-YSort-Schlüssel durch die Renderkoordinaten des Hosts plus `2 * ZOffset` (bei einem Gebäude-Host mit `ZOffset >= 0` zusätzlich dessen maximales Animations-`YSort` + 16), ordnet Air-Stände mit negativem Offset vor und mit nicht-negativem Offset nach ihrem Host und lässt Nicht-`IsTrain`-Stände mit Drive/Walk/Mech/Hover/Ship der aktuellen Anzeigeschicht des Hosts folgen (mit Neu-Submit bei Schichtwechsel; `IsTrain` behält eigene Schicht und normale Schlüssel)); der `FootClass::GetZAdjustment`-Hook gibt einem Nicht-`IsTrain`-Stand den ZAdjustment des Hosts zurück, mit einem Gebäude-Host bei `ZOffset < 0` zuzüglich 3, sonst `-AdjustForZ(Stand-Z)`, dem minimalen Animations-`ZAdjust` des Gebäudes (inklusive Turret-Slot 9) und -14); `IsTrain`-Zugwaggons werden unterstützt: Der Host nutzt sein eigenes `StandTrainCabinLength` (Standard 512, nichtpositive Werte gelten als 512) als Waggonabstand, zeichnet an der Spitze einen Spurpunkt aus aktueller Koordinate und Ausrichtung auf, sobald er sich mehr als `min(16, Abstand)` Leptons bewegt, und entfernt den ältesten Punkt ohne Erhöhung der Gesamtstrecke, wenn die Punktzahl `(AE-Instanzzahl + 1) * Abstand` überschreitet; Zug-Stände teilen einen in Kindreihenfolge ansteigenden Spurpunktzeiger, wählen den Punkt mit mindestens einem Waggonabstand entlang der Spur (Rückfall auf `Stand.Offset`, wenn kein Punkt existiert) und übernehmen dessen Koordinate und Ausrichtung; beim Anhängen eines Zug-AEs werden Kinder nach `CabinHead`/`CabinGroup` geordnet (`CabinHead=no` fügt standardmäßig vorne ein, `CabinHead=yes` hängt an, und bei `CabinGroup>=0` kommt ein Nicht-Kopf-Kind vor das erste Gruppenkind, ein Kopf-Kind vor das letzte Gruppenkind), sodass aufeinanderfolgende Waggons aufeinanderfolgende Spurpunkte belegen).

Residuen: Die übrigen Effekt-/Statusmodule werden in `KratosAeType` gelesen, ihre
Laufzeitkonsumenten sind aber noch nicht angeschlossen (`ECM`, `Info`, `Pump`,
`AntiBullet`, `Vector`, die Immunitätspartikel für „gleiche Seite wie Schütze",
Bullet-Zielanbringung und dynamische `EffectData`-Aktivierungsgates wie `AffectWho` sowie
`Powered`/`DeactiveWhenCivilian` auf noch nicht angeschlossenen Modulen); `AttachFire.SimulateBurst` ist angeschlossen, aber Kratos' `TrajectoryData.ReverseVelocity` (legt das anfängliche `FlipY`-Vorzeichen fest) wird noch nicht gelesen, daher ist die Anfangsspiegelung stets `+1`; `GiftBox` `InheritPassenger` (wird in Upstream v0.2.4 nur gelesen/serialisiert und als Host-Standardwert genutzt, ohne Laufzeitkonsumenten);
`DamageReaction`/`DamageControl`-DamageText-UI
ist nicht angeschlossen (die Antwortanimationen über `Anim`/`AnimFLH`/`AnimDelay` laufen jetzt); reflektierter Schaden nutzt den direkten Schadens-Follow-up mit C4-Warhead und
`ignore_defenses` statt gamemds warheadlosem `TakeDamage(amount, crewed)`. Die meisten
Schlüssel werden bereits gelesen, aber noch nicht verwendet.

Quellen:
[AttachEffectData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectData.h),
[AttachEffectScript.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectScript.cpp),
[AttachEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/ObjectType/AttachEffect.cpp),
[Finder.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Finder.cpp),
[Weapon.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Weapon.cpp),
[ImmuneEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/ImmuneEffect.cpp),
[DamageSelfEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/DamageSelfEffect.cpp)
und
[DestroySelfState.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/StateType/State/DestroySelfState.cpp).

## Originalprojekt und Autoren

VERA20K implementiert das Verhalten in Rust. `Kratos.dll` wird nicht geladen und Kratos-Binärdateien werden nicht neu verteilt; jedes portierte Stück ist aus der daneben genannten Kratos-Quelle übersetzt.

Dieses Produkt enthält Software, die vom Kratos PP-Autor entwickelt wurde.

[Kratos PP](https://github.com/ChrisLv-CN/KratosPP) ist die C++-Portierung von **DPKratos**, erstellt von **双杀步枪 (ChrisLv_CN)** (Entwickler), mit **艾木魁 (M.Kenosis)** (Design) und **冲冲冲14782** (Testen). Es baut auf [DynamicPatcher](https://github.com/Xkein/YRDynamicPatcher) von **Xkein** auf und würdigt die Ares- und Phobos-Entwickler. Kratos PP ist unter der LGPLv3 ([license](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/KratosPP.txt)) lizenziert, die im GPLv3-Kombinationswerk von VERA20K erhalten bleibt.

Die hier portierten Funktionen stammen aus:

- Infanteriefeuer-Offsets (`CrawlingFLH`) – **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/CrawlingFLH.cpp` und `CrawlingFLHData.h`.
- Reine Luftabwehrprojektile (`AAOnly`) – **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- Waffengeldtor (`NoMoneyNoTalk`) – **双杀步枪 (ChrisLv_CN)**, `src/Ext/TechnoType/Status/CanFireCheck.cpp`.
- KI greift Verbündete an (`AllowAIAttackFriendlies`) – **双杀步枪 (ChrisLv_CN)**,
  `src/Ext/Common/CommonStatus.h` und `src/Hooks/StandExtHook.cpp`.
- Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer (`AllowDamageIfDebrisHitWater`,
  `AllowAnimDamageTakeOverByKratos`, `WakeAnimOnWater`, `ExpireAnimOnWater`,
  `Weapon.AllowDamage`, `Warhead.PlayAnim`, `AllowMakeVoxelDebrisByKratos`) –
  **双杀步枪 (ChrisLv_CN)**, `src/Hooks/AnimExtHook.cpp`,
  `src/Ext/AnimType/AnimStatus.cpp`, `src/Ext/AnimType/AnimDamageData.h`,
  `src/Hooks/TechnoExtHook.cpp`, `src/Hooks/BulletExtHook.cpp` und
  `src/Ext/Common/ExpandAnimsManager.cpp`.
- AttachEffectTypes-Kern und die implementierten Effektmodule –
  **双杀步枪 (ChrisLv_CN)**, `src/Ext/EffectType/AttachEffectData.h`,
  `src/Ext/ObjectType/AttachEffect.cpp`, `src/Ext/Helper/Finder.cpp`,
  `src/Ext/Helper/Weapon.cpp`, `src/Ext/EffectType/Effect/ImmuneEffect.cpp`,
  `DamageSelfEffect.cpp` und `src/Ext/StateType/State/DestroySelfState.cpp`.

## VERA20K-Portierungsguthaben

Bei den Rust-Ports handelt es sich um einzelne VERA20K-Beiträge; GitHub-Benutzernamen benennen die zusammengeführten Pull-Anfragen, die jede Kette trugen:

- **1372704087** – der Kratos-Schalter, der Liegendschuss-Offset (`CrawlingFLH`), das Nur-Luft-Projektil (`AAOnly`), das Waffengeldtor (`NoMoneyNoTalk`), der Schalter für KI-Angriffe auf Verbündete (`AllowAIAttackFriendlies`) sowie Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer (`AllowDamageIfDebrisHitWater`, `AllowAnimDamageTakeOverByKratos`, `WakeAnimOnWater`, `ExpireAnimOnWater`, `Weapon.AllowDamage`, `Warhead.PlayAnim`, `AllowMakeVoxelDebrisByKratos`) sowie der AttachEffectTypes-Kern.

简体中文:[Kratos-Erweiterungsunterstützung](../zh-CN/kratos.md) · [Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md).

## Ein Stück hinzufügen

Ein portiertes Stück liest seine Schlüssel in `kratos_read`, was diese Lesevorgänge als die eines Kratos-Lesers markiert; der Switch zählt dann einen Schlüssel, den kein anderer Leser gefunden hat. Die Schlüssel, ihre Standardeinstellungen und ihre Klammern stammen von Kratos PP und von `gamemd.exe`, wo Kratos sie einhakt, nicht aus einer Liste; die Adresse der nativen Site steht neben dem Rust. Ein Spiel ohne Schlüssel behält den nativen Pfad bei.

### Ein Stück, ein Modul

Geben Sie die Tonarten, Vorgaben und Entscheidungen eines Stücks in `src/rules/<ext>_<feature>.rs` ein, mit Tests in `<ext>_<feature>_tests.rs`. Sein Leser folgt der entsprechenden Kratos `Read` Methode. Die Simulation verwendet die Entscheidung dort, wo sie diesen Wert benötigt.

Beispielsweise implementiert `kratos_crawling_flh.rs` `Ext/TechnoType/CrawlingFLHData.h`. Sein Leser füllt `WeaponOffsets.crawling` und `WeaponOffsets.elite_crawling` aus. `get_weapon_record` bittet um eine geliehene Ansicht für `flh(slot, elite, prone)`. Wenn Sie beide Felder in ihrer ursprünglichen Befehl belassen, bleibt das vom Spieler gespeicherte Layout erhalten, in dem Feldnamen und -typen sowie deren Befehl aufgezeichnet werden.

Daten auf Typebene gehören zum gemeinsamen `RuleSet`, sodass alle Einheiten eines Typs die gleichen Offsets bei 20.000 Einheiten verwenden.
