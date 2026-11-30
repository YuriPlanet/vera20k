---
layout: default
title: "VeraX-Erweiterung"
lang: de
---

# VeraX-Erweiterung <a id="verax-extension"></a>

[English](../verax.md) · [简体中文](../zh-CN/verax.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


VeraX ist VERA20Ks eigener Erstanbieter-Erweiterungsnamensraum, getrennt von den Ares-, Phobos- und NPatch-Kompatibilitätsfunktionen. Erstellen Sie es explizit:

```sh
cargo run --release --bin vera20k --features verax
```

Die `verax`-Funktion kompiliert derzeit nur das Hot-Reload der Skirmish-Karte. Der Smart-Befehl Strg+D (früher AutoLoad) ist jetzt eine praktische Erstanbieterfunktion in jedem Build. Die Optionen für durchscheinende Nebel- und Hochgelände-Gebäudeaufzüge sowie die Fußwegüberlagerung in „Origins und zugehörige Eigenarbeiten“ sind benachbarte VERA-Arbeiten, keine VeraX-Funktionen.

## AutoLoad (aus VeraX verschoben) <a id="autoload-moved-out-of-verax"></a>

Strg+D begann als VeraX AutoLoad: Es gab gewöhnliche Enter-Befehle, die ausgewählte Infanterie und Fahrzeuge auf nahegelegene Transporter verteilten. Mittlerweile wurde es zu einem Standard-Komfort-Hotkey nur für Einzelspieler entwickelt: Es wählt eine von neun Kontextaktionen aus der gesamten Auswahl aus (Transportladung, Garnison, Ingenieurreparatur/Eroberung, C4-Sabotage, Spionageinfiltration, Ivan-Bomben, Tesla-Spulenladung, Panzerbunkereintritt und Bioreaktorbeschickung), wobei jede einzelne gewöhnliche Befehle ausgibt und durch die eigene schreibgeschützte Berechtigung der Engine gesteuert wird. Der Modus wird aus der spezifischsten Fähigkeit ausgewählt, die jede ausgewählte Einheit gemeinsam hat; Gemischte Gruppen machen nichts außer Transport und Beladung. `HotkeyCommand::AutoLoad` und die Profilbindung `AutoLoad=` werden aus Gründen der Speicher-/Wiedergabekompatibilität beibehalten, das Verhalten wird jedoch nicht mehr durch `verax` gesteuert. Die Implementierung ist `src/app/input/smart_command.rs`.

## Hot-Reload der Karte <a id="map-hot-reload"></a>

Ohne diese Erweiterung wird die Skirmish-Kartenliste beim Start einmal gescannt, sodass eine in das Spielverzeichnis kopierte Karte erst nach dem Neustart sichtbar ist. Ein VeraX-Build scannt das Verzeichnis jedes Mal erneut, wenn das Dialogfeld „Skirmish-Karte auswählen“ geöffnet wird (`SessionClass::ScanMultiplayerMapFiles` @ `0x00699980` erneut), sodass die neue lose Karte `.pkt`, `.yrm` oder `.yro` und ihre Zeilen ohne Neustart angezeigt werden. Bereits aufgelistete Zeilen werden nicht dupliziert und die aktuelle Auswahl folgt weiterhin derselben Kartendatei, wenn der Index beim erneuten Scannen verschoben wird.

Dies ist kein Verzeichniswächter: Die Liste ändert sich beim nächsten Öffnen des Auswahlmenüs. Netzwerklobbys behalten ihren Start-Snapshot, da die Kartenliste lokal ist und jeder Peer immer noch denselben Katalog vergleichen muss.

## Ursprünge und damit verbundene Eigenarbeiten <a id="origins-and-related-first-party-work"></a>

VeraX bündelt keine Binärdateien oder Quellen von Drittanbietern. Seine Ideen und die damit verbundene Präsentationsarbeit stammten von:

- **AutoLoad** folgt der Fahrzeugladeidee, die in einem Video des Bilibili-Benutzers [335956233](https://space.bilibili.com/335956233) gezeigt wird. VERA implementiert seine eigene Zuweisungs-, Bereichs- und Befehlsrichtlinie; Die Binärdatei und die Quelle des Erstellers werden nicht verwendet und sind nicht erforderlich, um das beobachtete Verhalten zu reproduzieren.
- **Transluzenter Nebel** ist eine eigene Idee von VERA und nicht von einer Erweiterung kopiert. Es handelt sich um eine Client-Grafikoption (`[graphics] translucent_fog=true`, standardmäßig deaktiviert für den Einzelhandelslook), die das Gelände durch Nebel hindurch sichtbar hält und gleichzeitig unsichtbare feindliche Objekte, feindliche Projektile und Wände verbirgt. Es wird nicht durch die `verax`-Funktion gesteuert.
- **Hochgelände-Gebäudeaufzug** ist VERAs eigene Client-Grafikoption (`[graphics] high_terrain_building_lift=true`, standardmäßig deaktiviert, um dem Original zu entsprechen). Ab Geländeebene 15 zeichnet das Originalspiel ein Gebäude 1–2 Pixel unterhalb seiner Kachelreihe und die Kacheln verdecken diesen Teil seiner Basis. Die Option zeichnet das Gebäude stattdessen an seiner Kachelreihe. Es verändert nur das Bild.
- **Fußwegschritte** ist eher ein Diagnose-Overlay als eine Erweiterungsfunktion. In `dev-overlays` Builds zeichnet `Ctrl+Shift+O` die verbleibenden Pfadzellen und Schrittbeschriftungen für ausgewählte Bewegungseinheiten (`src/app/diagnostics/debug_overlays.rs`). Release-Builds (`--no-default-features`) enthalten es nicht. Die Präsentation folgt einem Video des Bilibili-Benutzers [1995852436](https://space.bilibili.com/1995852436); Es werden keine Binärdateien oder Quellen von Drittanbietern verwendet.

## Namensraum <a id="namespace"></a>

`--features verax` kompiliert `rules::VERAX_ENABLED`. Nur VeraX-Leser erhalten ihre Schlüssel und Befehle unter `#[cfg(feature = "verax")]`. Die Verteilung und der Bereich von AutoLoad entsprechen der VeraX-Eingaberichtlinie. Seine gewöhnlichen Eingabeaufträge und Boarding-Zulassungen verwenden die nativen Triebwerksbesitzer wieder (`FootClass::ClickedAction` bei `0x004D74E0`, `UnitClass::Receive_Radio` bei `0x00737430`). VeraX ist orthogonal zu den anderen Erweiterungen: Es kombiniert mit Ares, das jeder Build enthält ([Ares](ares.md)), und mit `phobos` und `npatch` (`--features phobos,npatch,verax`). Die Kompatibilitätsregel und das Muster für zwei Erweiterungen, die eine native Site berühren, finden Sie in [NPatch compatibility](npatch.md#cross-extension-compatibility).

简体中文:[Erweiterungsunterstützung und ursprüngliche Autoren](zh-CN/credits.md).
