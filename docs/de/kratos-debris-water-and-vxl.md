---
layout: default
title: "Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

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
