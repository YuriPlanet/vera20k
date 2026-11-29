---
layout: default
title: "Ares INI-Syntax"
lang: de
---

# Ares INI-Syntax <a id="ares-ini-syntax"></a>

[English](../ares-ini-syntax.md) · [简体中文](../zh-CN/ares-ini-syntax.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Ares-Start bindet den INI-Textleser von gamemd, `INIClass::LoadFromStraw` (`0x525A60`), ein, sodass jede geladene INI drei Erweiterungen erhält: `+=` Schlüssel, `[Child]:[Base]` Abschnitte und später wiederholte Schlüssel. In einem Spiel, das auf die Ares-Art gelesen wird ([Ares](ares.md)), da ein ausgewählter Mod, der `ares.mix` versendet, es schafft, fügt jeder Build sie dort hinzu, wo der Leser portiert ist: `IniFile::from_str` / `from_bytes` ([`ini_ares_syntax.rs`](../src/rules/ini_ares_syntax.rs)). Regeln, Grafik, KI, Modus, Karte, Sound, EVA, Thema, Benutzeroberfläche und Einstellungs-INIs werden alle darüber geladen. Andere Spiele behalten den nativen Leser.

```ini
[VehicleTypes]
+=TANK2          ; becomes var_0, var_1, ...

[TANK2]:[MTNK]   ; starts with MTNK's entries
Sight=9
Sight=10         ; the later Sight wins
```

## Verhalten <a id="behaviour"></a>

`LoadFromStraw` hat zwei Arme, abhängig davon, ob die INI bereits einen Abschnitt enthält. Ein neuer Ladevorgang erstellt jeden Abschnitt und verknüpft ihn, sobald er beendet ist. Beim Laden in eine INI mit Abschnitten (`0x525BFA`) wird jeder Eintrag mit `INIClass::PutString` (`0x528660`) geschrieben, was einen Schlüssel ersetzt und ihn zuletzt auflistet. `ReadCCFile` lädt jede Ares-`[#include]`- und Phobos-`$Include`-Datei auf diese Weise in die INI, die sie auflistet, sodass ein Spiel, das die Ares-Methode liest, enthaltene Dateien in die Root-INI (`IniFile::merge_load`) lädt, anstatt sie mit `IniFile::merge` zu komponieren. Das gilt auch für einen Build mit `phobos`, der für ein Spiel im Standardformat `merge` beibehält. Die `[#include]`-Einträge einer Datei werden mit denen des Stammverzeichnisses verknüpft, sodass der Include-Walk sie als Nächstes liest. Zu diesen Einträgen gehört eine nicht abgeschlossene letzte Zeile, die dieser Arm lädt.

- **`+` Schlüssel.** Ein Schlüssel, der genau `+` ist, wird zu `var_<n>`. Ein Zähler bedient beide Arme. VERA nummeriert per INI und setzt sich dabei durch die enthaltenen Dateien fort, sodass eine Registry wie `[BuildingTypes]` jeden Eintrag zuordnet, einschließlich der Einträge aus den enthaltenen Dateien. Ebenen (Regeln, Modus, Karte) sind separate INIs. Jeder wird auf einem eigenen Pass begangen, sodass gleiche `var_` Namen in zwei Ebenen nicht kollidieren.
- **Vererbung.** Der Text nach dem `]` einer Kopfzeile kann eine Basis benennen: Leerzeichen, `:`, Leerzeichen, `[name]`, ohne `;` vor seinem `]`. Die Einträge der Basis werden der Reihe nach unter dem Namen des Kindes geschrieben. Sie stammen aus der geladenen INI, daher muss die Basis bereits geladen sein: früher in derselben Datei oder in der einschließenden Datei oder einer früher eingebundenen Datei. Eine fehlende oder spätere Basis protokolliert eine Warnung und kopiert nichts, und eine Karte kann keinen Regelabschnitt erben. In einer eingebundenen Datei ersetzen dann die eigenen Schlüssel des Kindes die kopierten. Bei einem Neuladevorgang, wie bei einem Root `rulesmd.ini`, erfolgt der Kopiervorgang, bevor der untergeordnete Abschnitt verknüpft wird. Ein Kind mit eigenen Schlüsseln wird daher zu zwei Abschnitten eines Namens, und die Leser sehen, was auch immer der native CRC-Index antwortet. Das ist das Verhalten von Ares selbst (Ares-Bug 895552: Vererbung in der Hauptregeldatei verliert Schlüssel). Der erste Header einer eingebundenen Datei erbt nie: Der Reader verarbeitet ihn vor der Hooked-Loop.
- **Wiederholte Schlüssel.** Ein Schlüssel, dessen CRC ein früherer Eintrag des Abschnitts hat, löscht diesen Eintrag, sodass der spätere Wert gewinnt und zuletzt aufgeführt wird. Ohne Ares gewinnt der Erste. Dies gilt auch für Einzelhandelsdateien, die Schlüssel wiederholen.

Die Analyse ist deterministisch. Karten- und INI-Digests, Multiplayer-Inhalts-Hashes und `GetCRC` alle Hashes der resultierenden Einträge. Ein gespeichertes Spiel speichert die verarbeiteten INIs und analysiert sie nicht erneut. Der `+`-Zähler wird nicht gespeichert: Es wird nichts in eine gespeicherte INI geladen.

## Haken <a id="hooks"></a>

| gamemd | Ares.dll | Name | VERA |
|---|---|---|---|
| `0x5260A2` | `10065280` | INIClass_Parse_IteratorChar1 | `ares_syntax::load_fresh` (`iterator_key`) |
| `0x525D23` | `100652F0` | INIClass_Parse_IteratorChar2 | `ares_syntax::load_into` (`iterator_key`, Wert in den Puffer geschnitten) |
| `0x525DDB` | `100655E0` | INIClass_Parse_IniSectionIncludes_PreProcess2 | `load_fresh` → `pre_process` (`10065470`) |
| `0x525E44` | `10065580` | INIClass_Parse_IniSectionIncludes_CopySection2 | `load_fresh` → `copy_section` (`10065380`) |
| `0x525CA5` | `100655B0` | INIClass_Parse_IniSectionIncludes_PreProcess1 | `load_into` → `pre_process` |
| `0x525C28` | `10065550` | INIClass_Parse_IniSectionIncludes_CopySection1 | `load_into` → `copy_section` |
| `0x5260D9` | `10065610` | INIClass_Parse_Override | `load_fresh` → `replace_entry` |

`put_string` Ports `INIClass::PutString`. Suchvorgänge nach Namen folgen `INIClass::GetSection` (`0x526810`), einschließlich des zwischengespeicherten Paars, das antwortet, bevor der Index sortiert wird. Diese Suchvorgänge entscheiden, welcher gleichnamige Abschnitt bei einer späteren Basissuche gefunden wird.

## Reste <a id="residuals"></a>

- Die native `+`-Nummerierung wird in allen geladenen INI seit dem letzten Löschen des Szenarios fortgesetzt, da `Ares::Clear` (`10004D90`) sie zurücksetzt. Die Namen von VERA sind innerhalb jeder INI eindeutig, können sich jedoch in der Nummer unterscheiden. Ein Mod-Schlüssel mit dem wörtlichen Namen `var_<n>` und `GetCRC` im Vergleich zu einem nativen Peer kann den Unterschied erkennen. Auch zwei Ebenen können nativ einen Namen teilen, da jede Ebene ihre eigene INI ist.
- Das zwischengespeicherte Abschnittspaar wird nur innerhalb eines Ladevorgangs verfolgt. Die Leser von VERA durchsuchen den sortierten Index, der sich nur unterscheidet, wenn ein Leser zuerst nach dem Nachnamen fragt, nach dem eine Ladung gesucht hat, und dieser Name besteht aus zwei Abschnitten.
- Ein Header in der nicht abgeschlossenen letzten Zeile einer eingebundenen Datei verlässt seinen Basissatz für den ersten Header des nächsten Ladevorgangs. VERA lässt es fallen.
- Die `[#include]`-Einträge jeder enthaltenen Datei werden der Liste der Wurzel hinzugefügt, und ein Spaziergang liest sie der Reihe nach (`CCINIClass_ReadCCFile2` `10064660`; siehe [INI directives](ini-directives.md)). Eine Datei, die den durchlaufenden Eintrag ersetzt, wird nativ über den freigegebenen Speicher gesendet. VERA liest den ersetzenden Eintrag und die darauf folgenden Root-Einträge.

Es ist kein RNG-Ziehen, Timer oder Trennen erforderlich.
