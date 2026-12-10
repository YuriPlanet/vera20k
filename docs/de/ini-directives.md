---
layout: default
title: "INI-Dateianweisungen"
lang: de
---

# INI-Dateianweisungen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

VERA erweitert Includes in seinem bestehenden INI-Quellenauswahlpfad. Ares `[#include]` läuft in jedem Build in einem Spiel, gelesen im Ares-Stil ([Ares](ares.md)), da ein ausgewählter Mod, der `ares.mix` ausliefert, es schafft. Phobos `[$Include]` und `$Inherits=` laufen ebenfalls in jedem Build: nativ sind `-Include` und `-Inheritance` Startschalter, und VERA hat keinen Startschalter, also sind die Daten des Dokuments selbst der Schalter. Andere INIs ohne diese Schlüssel behandeln sie als gewöhnliche, ungenutzte INI-Inhalte. Dies sind Erweiterungsanweisungen, keine native YR-Syntax. Dateien ohne Anweisungen behalten ihre native geparste Darstellung, ihr Verhalten bei doppelten Abschnitten, ihren Inhalts-Hash und ihre gespeicherte Codierung. Der rohe `IniFile`-Byte-Parser und Deserialisierer lädt niemals andere Dateien.

Die `$Inherits` Abschnittskopie-Richtlinie unten ist die in [Source mapping](#source-mapping) gutgeschriebene Ra2-Mono-Adaption, kein Ares- oder Phobos-Anspruch; Phobos' eigenes `$Inherits` liest sich durch einen anderen Haken.

```ini
[#include]
2=units.ini
10=weapons.ini

[ExampleUnit]
$Inherits=CommonUnit
Strength=250
```

## Vorrang und Grenzen

- Der `[$Include]` eines Dokuments läuft und übernimmt dessen `[#include]`, wie es Phobos `-Include` tut, indem es die Original-Bytes an den Ares-Hooks wiederherstellt (gamemd `0x474200`/`0x474314`). In einem Spiel, das nach Ares' Art gelesen wird, erweitert ein Dokument ohne `[$Include]` sein `[#include]`. Nativ führt ein Start einen Dialekt aus; VERA hat keinen `-Include`-Startschalter, also wählt das Vorhandensein des Abschnitts in jedem Build den Phobos-Dialekt, und ein einzelner `$Inherits=`-Eintrag erweitert nur die Vererbung, ohne ein `[#include]` anzutasten.
- Einschlusslisten werden in der gespeicherten Eintragsreihenfolge gelesen, während Ares sie mit `INIClass::GetKeyName` (`0x00526CC0`) durchläuft. Phobos iteriert den `EntryIndex` des Abschnitts, den CRC-Suchindex von gamemd; auch hier sorgt VERA für Ordnung. Numerisch aussehende Tasten liefern nur eindeutige Namen; Sie ordnen Lesevorgänge nicht neu.
- Das aktuelle Dokument wird vor den darin enthaltenen Dateien in beiden Dialekten gelesen. Nachkommen überschreiben ihr einschließendes Dokument, und spätere Listeneinträge überschreiben frühere. Ares dokumentiert das gleiche Ergebnis: Wurzel `[E1] Strength=200` plus eingeschlossenes `Strength=300` ergibt `300` ([official example](https://ares-developers.github.io/Ares-docs/new/misc/include.html)); Phobos sagt, dass der später gelesene Wert gewinnt. Ares' Tail Hook bei `0x474314` und Phobos' `CCINIClass_Load_Inheritance` bei `0x474230` verschmelzen beide nach dem Laden.
- Beide Dialekte lesen jede Datei einmal pro Root-Ladevorgang. Ares zeichnet jede Datei auf, die es liest (`CCINIClass_ReadCCFile1`), überspringt einen aufgelisteten Namen, der bereits aufgezeichnet wurde (ohne Berücksichtigung der Groß- und Kleinschreibung `_stricmp`) und löscht den Datensatz nur, wenn der äußerste Lesevorgang zurückkehrt; Phobos behält `SavedIncludes`. Eine fehlende aufgelistete Datei wird von Ares übersprungen und ist unter Phobos (`Debug::FatalErrorAndExit`) fatal.
- Jede eingebundene Datei wird nativ über den Merge-Zweig von `LoadFromStraw` in die INI geladen, die sie auflistet. Ein Spiel, das auf die Ares-Art gelesen wird, macht dasselbe, mit den Parser-Hooks von Ares ([Ares INI syntax](ares-ini-syntax.md)); andere Spiele komponieren mit `IniFile::merge`.
- Die `[#include]`-Liste einer eingebundenen Datei wird mit der Root-Liste verknüpft. Ares durchläuft diese eine Liste mit einem Index, den jede Verschachtelungsebene gemeinsam hat (`CCINIClass_ReadCCFile2` `10064660`), sodass die verbleibenden Einträge eines übergeordneten Elements gelesen werden, bevor die Einträge, die sein untergeordnetes Element hinzufügt. Ein untergeordneter Eintrag, der einen Schlüssel wiederverwendet, ersetzt den früheren Eintrag. Der Spaziergang wird ab dem zuletzt gelesenen Eintrag fortgesetzt (Ares' `GetKeyName` Hook `100651D0`), und VERA liest den ersten Eintrag, den es noch nicht gelesen hat. Rest: Wenn ein Kind den zu durchlaufenden Eintrag ersetzt, fährt Native mit dem freigegebenen Speicher fort. VERA liest den ersetzenden Eintrag und die darauffolgenden Einträge.
- Rest: Phobos durchläuft seinen freigegebenen `$Include`-Abschnitt nach jeder Datei erneut und überspringt gespeicherte Namen. VERA folgt stattdessen der Tiefe der `$Include`-Liste jeder Datei zuerst, sodass bei verschachtelten Phobos-Listen die verbleibenden Einträge eines übergeordneten Elements nach der Liste des untergeordneten Elements gelesen werden.
- Die Vererbung wird nach der vollständigen Include-Erweiterung ausgeführt. `$Inherits=A,B` kopiert nur fehlende Schlüssel: Von Kindern erstellte Werte gewinnen, dann der erste liefernde übergeordnete Abschnitt, sodass ein linker Elternteil Vorrang vor einem rechten hat. Die Vererbung ist rekursiv und je Elternteil tiefenorientiert. Ein Elternteil darf an beliebiger Stelle im Dokument stehen, nicht nur über dem Kind, weil die Kopie den gesamten Speicher durchläuft. Ein Elternteil wird über die native CRC-Suche aufgelöst, die die ASCII-Groß-/Kleinschreibung ignoriert, wie bei Phobos; leere Listeneinträge werden übersprungen. Direktivenschlüssel werden nicht vererbt.
- Phobos dokumentiert, dass `-Inheritance` die `[A]:[B]`-Vererbung von Ares deaktiviert, aber sein Code entfernt diesen Hook nicht; VERA behält beide bei, so wie Phobos tatsächlich läuft. Ein Dokument, das beide verwendet, erhält beide.
- Fehlende Dateien, Rückruffehler, fehlende Eltern, Zyklen und Tiefengrenzen führen zu einer strukturierten Diagnose mit der Quell- und Referenzkette. Die Standardrichtlinie warnt und überspringt den fehlgeschlagenen Verweis. Unabhängige Referenzen bleiben bestehen, mit der Ausnahme, dass eine fehlende Phobos `$Include`-Referenz immer fatal ist. Strikte Aufrufer lehnen den eigenen Kandidaten bei der ersten Diagnose ab.
- Die standardmäßige Tiefenbegrenzung liegt bei 64 Referenzkanten unterhalb der aktiven Wurzel, eine VERA-Sicherheitsgrenze, da native keine hat. Es wird vor dem nächsten Include-Lesevorgang überprüft. Abgeschlossene Elternteile der Vererbung können ohne Abstieg wiederverwendet werden.
- Vererbungskopien werden ebenfalls mit einem Gesamtbudget für erweiterten Text verrechnet, das vor jeder Kopie und nur für Einträge überprüft wird, die das Kind nicht verfasst hat: 64-mal der eigene Schlüssel- und Werttext des verfassten Dokuments, mindestens 1 MiB und höchstens 32 MiB. Die Tiefen- und Zyklusgrenzen können einen Elternteil nicht an viele Kinder binden; das Mehrfache lässt Raum für eine recht breite Verbreitung, während ein kleines Dokument kein großes Geschäft lizenzieren kann. Bei einer Überschreitung des Budgets schlägt der Ladevorgang immer fehl, anstatt einen teilweise geerbten Speicher zu veröffentlichen, wie es bei der 1024-Include-Reference-Grenze der Fall ist. Retail-Inhalte liegen weit darunter.
- Logische Include-Identitäten normalisieren die Schrägstrichrichtung, Punktsegmente und die ASCII-Schreibweise unabhängig vom Host-Betriebssystem/CWD. Die Dateisuche bleibt beim vorhandenen VFS. Alle Include-Referenzen verwenden dasselbe Ressourcenstammverzeichnis, nicht das Hostverzeichnis der einschließenden Datei. Dadurch werden weder willkürlicher Host-Pfad-Zugriff noch neue MIX-Mounts hinzugefügt.
- Jede zusammengesetzte INI kostet eine Abschnittsdurchquerung für `$Inherits=`, auch wenn sie keinen enthält; die Tiefen-, Referenz- und Textgrenzen begrenzen die folgende Erweiterung, und Retail-Daten enthalten keinen solchen Eintrag.

Es gelten weiterhin native lexikalische Regeln, einschließlich der genauen Abschnitts-/Schlüssel-Schreibweise, weggelassener leerer Werte und eintragsloser Abschnitte, Byte-Erweiterung und der physischen Zeilenbegrenzung. Dadurch wird absichtlich weder der UTF-8-Parser von Mono übertragen noch die Original-YR-Lexierung geändert, um sie an einen anderen Erweiterungsdialekt anzupassen. Insbesondere kann ein leerer Direktivenabschnitt, der vom nativen Parser verworfen wurde, keinen anderen analysierten Abschnitt überschreiben. Die Tiefenbeschränkung begrenzt die aktive Rekursion, nicht die gesamte Diagrammgröße oder die wiederholte DAG-Erweiterungsarbeit; Stattdessen funktionieren das Einschluss-Referenz-Limit, das 32-MiB-Inclusive-Source-Budget und das Expanded-Text-Budget-Budget. Undurchsichtige Ressourcenaliase sind keine Dateisystem-/Symlink-Sandbox. Optionale Ebenen behalten ihre bestehende Fehlerrichtlinie bei: Ein nicht verfügbares oder fehlgeschlagenes `langrule.ini`, `soundmd.ini` oder `evamd.ini` wird mit einer Warnung übersprungen, sodass ein schwerwiegender Phobos-Include-Fehler in einer dieser optionalen Dateien den Start nicht abbricht. Erforderliche Regeln, ART, KI und Kartenauswahl verbreiten es. Original/Kein Mod überspringt `langrule.ini` vollständig; die optionale Auswahl und Erweiterung gilt nur für ausgewählte Mods.

## Produktionsintegration

In jedem Build erweitert `rules::retail_sources::select_ini` die Anweisungen, bevor die ausgewählten physischen Snapshots an den vorhandenen geordneten Regeleigentümer übertragen werden. `DirectiveOptions::production` ermöglicht den Ares-Dialekt in einem Spiel auf Ares-Art und den Phobos-Dialekt aus den Daten des Dokuments selbst: ein `[$Include]`-Abschnitt ersetzt dessen `[#include]`, und ein `$Inherits=`-Eintrag erweitert die Vererbung, ohne Build-Fähigkeit. Dieser gemeinsame Eintrag dient Regeln, fester Grafik, KI, Modus-/Kampagnendefinitionen, Sound und EVA. Der Themenkatalog verwendet denselben Eintrag, behält aber seine separate YR/RA2-Wiedergabelistenverwaltung bei. Asset-gestütztes Kartenspiel und Metadaten erweitern die dekodierte Karten-INI, bevor ihre Felder gelesen werden. Maps behalten die vorhandene physische Root-Quellenidentität, einschließlich MMX-Wrapper-Bytes.

Der Root `IniSourceIdentity` hasht immer noch die genauen Root-Bytes. `SelectedIni` stellt zusätzlich die enthaltenen physischen Quellen in der Reihenfolge der Durchquerung und eine strukturierte Diagnose bereit. Eingeschlossene Werte geben den vorhandenen effektiven INI/Regel-Hash und die gespeicherte verarbeitete INI ein. Beim Laden eines Snapshots wird der gespeicherte Inhalt gelesen. Include-Dateien werden nicht erneut geöffnet. Der gespeicherte Regeleigentümer und Snapshot-Header behalten die Build-Fähigkeit; ein Build mit einer anderen Fähigkeit lehnt die Speicherung ab, bevor er seine Simulation zulässt.

## Online-Räume und Karten

Der Snapshot eines benutzerdefinierten LAN-Raums packt in jedem Build die vom Host aufgelösten `[$Include]`-Dateien, und eine `$Inherits=`-Erweiterung geht in den effektiven Regel-Digest des Snapshots ein. Ein veröffentlichter Build, der diese Anweisungen nicht erweitert, berechnet daher aus demselben Mod einen anderen Digest, und der Raum lehnt den Start als Regelunterschied ab und nennt den Unterschied; ein Rollback kehrt zur Erweiterung dieses Builds zurück. Beide Seiten behalten die übliche Dateiprüfung, sodass ein manipuliertes oder unvollständiges Paket weiterhin vor dem Laden abgelehnt wird.

Eine Karte, deren `[$Include]` eine in der Installation fehlende Datei nennt, lässt sich nicht laden, da Phobos bei einem fehlenden Include beendet. Dieselbe Lesung erzeugt auch die Metadaten der Karte, sodass eine solche Karte aus einer Kartenliste verschwinden kann, statt mit anderen Werten zu erscheinen. Retail-Karten und Retail-Regeln tragen keinen dieser Schlüssel, ein Retail-Spiel bleibt unverändert.

VERA hat keinen `-Include`/`-Inheritance`-Startschalter: Ein Dokument mit `[$Include]` nimmt immer den Phobos-Dialekt anstelle seines `[#include]`, und ein Spieler kann für dieses Dokument zur Laufzeit nicht den Ares-Dialekt wählen.

Durch die Änderung werden keine anderen Spiel-Roots ausgewählt, kein beliebiger Archivstapel konfiguriert, andere Ares/Phobos-Gameplay-Tags portiert oder die Kompatibilität mit einem Mod hergestellt. Rohmetadaten-Helfer ohne Asset-Anbieter bleiben physische Leser. Ares- oder Phobos-DLLs werden nicht geladen.

## Nur-Lese-Probe

```text
asset ini-expand rulesmd.ini --ra2-dir <YR directory> --strict
asset ini-expand rulesmod.ini --ra2-dir <mod directory> --source-only --all-mixes --strict
asset ini-expand root.ini --ra2-dir <game directory> --max-depth 16
```

Der JSON meldet Root- und Abhängigkeitsidentitäten, Diagnosen, physische und eindeutige Abschnittszahlen, neu bereitgestellte Abschnitte und den effektiven INI-Hash. `--strict` lehnt Referenzfehler ab; der normale Modus meldet sie, ohne die gültigen Zweige auszublenden. `--all-mixes` ist die bereits existierende umfassendere Suche, die nur auf Tools beschränkt ist: Eine erfolgreiche Suche damit bedeutet nicht, dass der normale Archivstapel des Spiels diese Dateien findet. Das explizite schreibgeschützte `asset ini-expand`-Probe bleibt ohne eine der beiden Funktionen verfügbar und fragt nach beiden Dialekten (`DirectiveOptions::default`), wobei `$Include` bevorzugt wird, wenn beide Abschnitte vorhanden sind. Es verwendet den gleichen Parser, Anbieter und Traversal wie das aktivierte Gameplay. Weder der Testerfolg noch eine bestandene Regression sind ein In-Game-Akzeptanztest für einen Mod.

`--source-only` erstellt ein explizites INI-Tool-Ressourcenstammverzeichnis ohne den für das normale Spiel erforderlichen Archiv-Bootstrap (z. B. ein MOD-Verzeichnis ohne `multimd.mix`). Es liest selbstständig lose Root-Dateien; beim Hinzufügen von `--all-mixes` wird der vorhandene Disk-MIX-Tool-Scan verwendet. Der JSON markiert dies als `tooling_ini_root`, nicht als Spielarchivstapel. Der Spielkonstruktor und seine Prüfungen auf erforderliche Medien bleiben unverändert. Dieser Modus verspricht nicht die native Archivpriorität für ein MOD.

## Quellenzuordnung <a id="source-mapping"></a>

Die Include- und Vererbungsdurchquerung wurde von **baixiong443**s ra2-mono `IniFile` angepasst, einschließlich der Korrektur der begrenzten Durchquerung. `$Inherits` bleibt diese Anpassung; seine nicht festgeschriebenen Dateien werden bei einem veröffentlichten Spender-Commit nicht beansprucht. Dieser Beitrag steht unter VERAs GPLv3; es wird kein Ares/Phobos C++ importiert.

| native Quelle | VERA-Adaption |
| --- | --- |
| Ares.dll `CCINIClass_ReadCCFile1`/`2` Hooks (gamemd `0x474200`/`0x474314`, `ReadCCFile` `0x4741F0`) | Ares-Dialekt in `rules/ini_directives.rs`: ein Spaziergang über die gemeinsam genutzte Liste gespeicherter Befehl, Überspringen einmal pro Root-Ladevorgang, Überspringen fehlender Dateien, Zusammenführen nach dem Laden |
| Ares `INIClass::GetKeyCount` `0x526960`, `GetKeyName` `0x526CC0`, `ReadString` `0x528A10` | `IniSection::physical_entries` walk plus `read_name` with the native `0x80` buffer capacity |
| Phobos `src/Misc/Hooks.INIInheritance.cpp` (`CCINIClass_Load_Inheritance` `0x474230`) | Phobos-Dialekt: `$Include`, `SavedIncludes` einmal pro Datei, schwerwiegende fehlende Datei, nach dem Laden zusammenführen |
| Phobos `src/Phobos.cpp` `-Include` (`0x474200`/`0x474314` wiederhergestellt) | Der `$Include` eines Dokuments übernimmt in jedem Build von dessen `[#include]`; der Abschnitt ist der Schalter, da VERA kein Startargument hat |
| ra2-mono `IniFile.cs` (`InheritFromParent`, `DirectiveTraversal`), `IniDirectiveProcessingOptions.cs` | `$Inherits` Richtlinie, strukturierte Diagnose, strikter Modus und die VERA-Tiefen-/Arbeitsgrenzen |
| `Ra2.Tests/IniDirectiveTests.cs` | `rules/ini_directives_tests.rs`, plus VERA VFS, typisierte Verarbeitung, Zuordnung, Hash und Wiederherstellung von Regressionen |

Beabsichtigte Anpassungen sind der native Parser/Merge des Hosts und unveränderliche Quell-Snapshots, root-relative VFS-Benennung anstelle der Host-CWD-Identität, VERAs begrenzte Tiefe/Arbeitsgrenzen (native hat keine von beiden) und strikte Lasten, die ihren eigenen Kandidaten verwerfen. Phobos' Eigenart, dass die erste Zeile übersprungen wird, wird nicht reproduziert: VERA analysiert die gesamte enthaltene Datei. Das dokumentierte Ares-Beispiel und die aus Ares.dll und der Phobos-Quelle gelesenen Include-Richtlinien werden durch Rust-Regressionen abgedeckt, nicht durch eine Ares-DLL-Ausführung.
