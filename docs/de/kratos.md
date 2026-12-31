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

## Unterstützte Funktionen

- [Liegend-Schussversatz](kratos-prone-firing-offset.md) (`PrimaryCrawlingFLH`, `ElitePrimaryCrawlingFLH`, `SecondaryCrawlingFLH`)
- [Reines Luftabwehrprojektil](kratos-aa-only-projectile.md) (`AAOnly`)
- [Waffengeldtor](kratos-weapon-money-gate.md) (`NoMoneyNoTalk`, `DontNeedMoney`)
- [KI darf Freunde angreifen](kratos-ai-attack-friendlies.md) (`AllowAIAttackFriendlies`)
- [Trümmerverhalten auf Wasser, Animationsschaden und VXL-Trümmer](kratos-debris-water-and-vxl.md) (`AllowDamageIfDebrisHitWater`, `WakeAnimOnWater`, `ExpireAnimOnWater`, `AllowMakeVoxelDebrisByKratos`)
- [AttachEffectTypes](kratos-attach-effect.md) (`AttachEffectTypes`, Effektschlüssel)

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
