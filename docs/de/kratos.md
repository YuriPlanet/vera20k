---
layout: default
title: "Kratos-Kompatibilität"
lang: de
---

# Kratos-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA20K startet eine Rust-native Portierung von [Kratos PP](https://github.com/ChrisLv-CN/KratosPP), der C++-Erweiterung für Yuri's Revenge. Wie Ares ist es in jedem Build enthalten, auch im Release-Build, und die Standardeinstellung „Auto“ aktiviert es, wenn die Daten eines Spiels dies erfordern.

## Der Kratos-Schalter

Kratos spielt in einem Spiel, dessen Regeln, Grafik, Modus oder Karte einen Schlüssel enthalten, den nur ein Kratos-Leser liest (`src/rules/kratos_switch.rs`). Der liegend schießende Leser verwendet das endgültige Infanteriebild nach Regel-, Modus- und Kartenüberschreibungen. Sein ART liest Reisen mit den verarbeiteten Regeln; die Antwort wird einmal entschieden, wenn die Regeln projiziert und mit ihnen gespeichert werden, sodass ein Speichern, ein Wiederholen und jeder Spieler in einem Online-Spiel sie erneut aus denselben Dateien erreichen kann. Das Protokoll benennt den entscheidenden Schlüssel, z.B. `Kratos plays in this game: [GI] PrimaryCrawlingFLH is a Kratos key`, damit ein Modder sehen kann, warum.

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

Kratos führt es in `TechnoStatus::CanFire_CheckWeapon` an seinem `TechnoClass::CanFire` Hook aus (`0x6FC339`, Ablehnung `0x6FCB7E` = ILLEGAL), und seine AE kann stattdessen den Wert liefern (`src/Ext/TechnoType/Status/CanFireCheck.cpp`). VERA liest die beiden Waffenschlüssel in `kratos_read` und beantwortet sie in `sim::combat::fire_error` neben den anderen Zweigen dieses Hakens. Der AttachEffect, der einen Wert liefert, wird nicht portiert: Es zählt nur der eigene Schlüssel der Waffe.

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

## VERA20K-Portierungsguthaben

Bei den Rust-Ports handelt es sich um einzelne VERA20K-Beiträge; GitHub-Benutzernamen benennen die zusammengeführten Pull-Anfragen, die jede Kette trugen:

- **1372704087** – der Kratos-Schalter, der Liegendschuss-Offset (`CrawlingFLH`), das Nur-Luft-Projektil (`AAOnly`), das Waffengeldtor (`NoMoneyNoTalk`) und der Schalter für KI-Angriffe auf Verbündete (`AllowAIAttackFriendlies`).

简体中文:[Kratos-Erweiterungsunterstützung](../zh-CN/kratos.md) · [Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md).

## Ein Stück hinzufügen

Ein portiertes Stück liest seine Schlüssel in `kratos_read`, was diese Lesevorgänge als die eines Kratos-Lesers markiert; der Switch zählt dann einen Schlüssel, den kein anderer Leser gefunden hat. Die Schlüssel, ihre Standardeinstellungen und ihre Klammern stammen von Kratos PP und von `gamemd.exe`, wo Kratos sie einhakt, nicht aus einer Liste; die Adresse der nativen Site steht neben dem Rust. Ein Spiel ohne Schlüssel behält den nativen Pfad bei.

### Ein Stück, ein Modul

Geben Sie die Tonarten, Vorgaben und Entscheidungen eines Stücks in `src/rules/<ext>_<feature>.rs` ein, mit Tests in `<ext>_<feature>_tests.rs`. Sein Leser folgt der entsprechenden Kratos `Read` Methode. Die Simulation verwendet die Entscheidung dort, wo sie diesen Wert benötigt.

Beispielsweise implementiert `kratos_crawling_flh.rs` `Ext/TechnoType/CrawlingFLHData.h`. Sein Leser füllt `WeaponOffsets.crawling` und `WeaponOffsets.elite_crawling` aus. `get_weapon_record` bittet um eine geliehene Ansicht für `flh(slot, elite, prone)`. Wenn Sie beide Felder in ihrer ursprünglichen Befehl belassen, bleibt das vom Spieler gespeicherte Layout erhalten, in dem Feldnamen und -typen sowie deren Befehl aufgezeichnet werden.

Daten auf Typebene gehören zum gemeinsamen `RuleSet`, sodass alle Einheiten eines Typs die gleichen Offsets bei 20.000 Einheiten verwenden.
