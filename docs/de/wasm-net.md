---
layout: default
title: "WASM-Online-Anpassung"
lang: de
---

# WASM-Online-Anpassung <a id="wasm-联机适配"></a>

[English](../wasm-net.en.md) · [简体中文](../wasm-net.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


[简体中文](wasm-net.md) | [English](wasm-net.en.md)

`wasm-net` Zugriff auf die vorhandene Online-Lobby und das UDP-Relay für die Browserversion hinzufügen. Standard-Builds, Desktop-Netzwerke und eigenständige Pakete, bei denen nur `wasm` aktiviert ist, verwenden weiterhin den ursprünglichen Pfad. Die Zugriffsmethode ist eine transparente Konvertierung zwischen WS und UDP: Der ursprüngliche Lobby- und Relay-Server, das Nachrichtenformat, das Ticket, die Hop-by-Hop-Authentifizierung, ACK, die zuverlässige Nachricht und das Befehlssequenzierungsprotokoll werden nicht geändert.

## Bauen und Adressieren <a id="构建和地址"></a>

Verwenden Sie [WASM-Buildanforderungen](wasm.zh-CN.md#构建), um das Rust-Ziel und die wasm-bindgen-CLI entsprechend der Sperrdatei zu installieren, und führen Sie dann Folgendes aus:

```sh
# 默认单机包
python3 tools/wasm/build.py

# 联网包，默认代理 wss://wss.vera20k.com
python3 tools/wasm/build.py --network

# 自定义代理地址在编译时嵌入，修改后需要重新编译
WS_PROXY_URL=wss://gateway.example.com python3 tools/wasm/build.py --network

# 本地验证
WS_PROXY_URL=ws://localhost:8788 python3 tools/wasm/build.py --network
```

Beide Modi werden an `target/wasm-dist/` ausgegeben, und `--profile release` kann hinzugefügt werden. Das Netzwerkpaket fügt `network.js` und `lobby.js` hinzu; Durch erneutes Drucken des eigenständigen Pakets werden diese beiden Dateien und die entsprechenden Importe entfernt, wodurch verhindert wird, dass das letzte Netzwerkprodukt geerbt wird.

`WS_PROXY_URL` ist der Proxy-Ursprung zur Kompilierungszeit, und der vollständige Standardwert ist `wss://wss.vera20k.com`. Der einzige Rust-Konfigurationseintrag ist [`net::udp::browser_proxy_url`](../src/net/udp.rs), und die Build-Umgebung wird über `option_env!` abgerufen; JS legt keinen Standardwert fest. Das Build-Tool lehnt Nullwerte, Anmeldeinformationen, Pfade, Abfragezeichenfolgen, Fragmente und Nicht-WebSocket-Schemata ab. `ws://` erlaubt nur Loopback-Adressen. Bei der normalen Bereitstellung wird `wss://` verwendet.

Die standardmäßigen zwei WS-Adressen sind `wss://wss.vera20k.com/game/primary/<relay>` und `wss://wss.vera20k.com/game/alternate/<relay>`, wobei `<relay>` der IPv4:Port des Tickets ist. Lobby Fetch verwendet HTTPS `/v1/*` derselben Autorität (lokales `ws:` entspricht `http:`). Es gibt keine Laufzeitadresseneinstellungen, localStorage oder Seitendomänen-Fallbacks. Der Standarddomänenname ist lediglich eine Build-Konvention und bedeutet nicht, dass der Dienst bereitgestellt wurde. `WS_PROXY_URL` ändert nichts an dem von der Lobby ausgegebenen `RelayGrant.address`; Das Relais wird durch diese Adresse bestimmt.

## LAN (`wasm-lan`) <a id="局域网c20"></a>

`python3 tools/wasm/build.py --network --lan` Erstellt das Paket `wasm-lan` und verpackt zusätzlich [`lan_rtc.js`](../tools/wasm/lan_rtc.js). Diese Funktion basiert auf `wasm-net` und verwendet dasselbe `WS_PROXY_URL`; Wenn es nicht aktiviert ist, wird im LAN-Menü weiterhin „Nicht unterstützt“ angezeigt. Die Webversion des LAN ist nur zwischen Browsern verbunden und kommuniziert nicht mit dem Desktop (auch die Build-Identität ist unterschiedlich).

Der `/lan/signal` des Gateways koordiniert nur Handshakes: Gruppen nach öffentlicher Netzwerk-Ausgangsadresse (IPv4-Volladresse, IPv6/64), weist `10.20.0.N` virtuellen Adressen den Gruppenmitgliedern zu und leitet WebRTC-Angebote/Antworten/Kandidaten innerhalb der Gruppe weiter. Spieldatagramme passieren das Gateway nicht. Erstellen Sie paarweise DataChannels für `negotiated`, `ordered:false` und `maxRetransmits:0` innerhalb der Gruppe, und die Partei mit der kleineren Adresse initiiert ein Angebot.

[`web_rtc.rs`](../src/net/web_rtc.rs) Ersetzt nur den physischen Socket während der LAN-Bindung (`0.0.0.0:1234/1236`); Der temporäre Port für die Online-Bindung verwendet weiterhin WS-Relay. Erkennung, Beitritt, Öffnen, ACK, Wiedergabe und Übereinstimmungsstatus werden alle vom ursprünglichen `lan_service` und `net::udp` verwaltet. Broadcast `255.255.255.255` Senden Sie eine Kopie an jedes verbundene Gruppenmitglied, ohne zu sich selbst zurückzukehren (die Selbstfilterung erfolgt ursprünglich nach Namen). Der Peer-Frame-Header besteht aus 4 Bytes und ist der Quell- und Zielport. Der Peer, der nicht bekannt oder nicht verbunden ist, wird als UDP-Paketverlust behandelt.

Durch die Signaltrennung wird der verbundene DataChannel nicht geschlossen. Beim erneuten Verbinden wird die ursprüngliche virtuelle Adresse abgefragt; Ändert sich die virtuelle Adresse, wird sie als neue LAN-Identität betrachtet. Der Browser verwendet standardmäßig mDNS, um die LAN-IP auszublenden. Netzwerke, die AP-Isolierung ermöglichen oder Multicast blockieren, sind möglicherweise nicht direkt verbunden. In diesem Fall kann `VERA_LAN_STUN` auf dem Gateway konfiguriert werden. TURN wird nicht bereitgestellt, da TURN den Spielverkehr weiterleitet. Ein Browser, der IPv4 ausführt, und ein Browser, der IPv6 im selben Netzwerk ausführt, werden in verschiedene Gruppen unterteilt.

## Zusammenstellungsisolation <a id="编译隔离"></a>

Das `wasm-net` der Wurzelkiste ermöglicht `wasm` und das `wasm-net` des Kerns; core fügt die optionale Abhängigkeit `wasm-bindgen` unter dem Browserziel hinzu. Der Browser-Netzwerkzweig des Produktionscodes prüft außerdem Folgendes:

```rust
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
```

| Bauen | Verwendete Implementierung |
| --- | --- |
| Desktop-Standard, Auslieferung, aktivieren Sie `wasm` oder `wasm-net` | Native UDP-, Ureq- und Thread-Planung |
| WASM ist nur `wasm` | aktiviert Der ursprüngliche eigenständige Pfad, der Netzwerkzugang wird nicht unterstützt |
| WASM aktiviert `wasm-net` | WS-Datagrammanpassung, Abruf und Laden des Browsers warten |
| WASM ist nicht aktiviert `wasm` | Originalkompilierungsfehler beibehalten |

Der unabhängige manuelle WASM-Workflow umfasst eigenständige bzw. vernetzte Versionen; Der Desktop-Workflow fügt keine Gateway- oder Knotenabhängigkeiten hinzu. Das Gateway befindet sich unter [`tools/wasm/gateway`](../tools/wasm/gateway/README.zh-CN.md), wird unabhängig installiert und ausgeführt und ist nicht Teil des Rust-Arbeitsbereichs.

## Übertragung und Service <a id="传输和服务"></a>

```text
现有在线大厅逻辑 → Fetch → 网关 /v1/* → 原 HTTPS 大厅
现有网络协议 → 浏览器 socket → WS /game/primary/<relay> → 独立 UDP socket → 票据指定的 relay
             浏览器 alternate → WS /game/alternate/<relay> → 另一 UDP socket
桌面客户端 → 原 HTTPS 大厅与 UDP relay
```

Eine WS-Binärnachricht ist ein vollständiges Original-UDP-Datagramm. Das Relay wird im WS-Pfad jeder Verbindung nur einmal angegeben; Das Datagramm fügt keinen Zieladressheader, JSON, Base64 oder benutzerdefinierten Handshake hinzu und verbindet die Pakete nicht. Authentifizierungs-, Erneuerungs-, ACK-, Wiedergabes-, Bestell- und Übereinstimmungsprotokolle werden immer vom ursprünglichen Eigentümer verwaltet. Bei WS OPEN handelt es sich nicht um eine Staffelzulassung; Das Verbinden von Ping/Pong stellt keine Bestätigung der Spielebene dar.

Jede WS-Verbindung belegt einen exklusiven verbundenen UDP-Socket. Der Quellport ist während des Überlebens stabil und verschiedene Spieler und Kanäle teilen sich keine Ports. Nur wenn das Relay im Pfad in der vom Administrator konfigurierten `VERA_RELAYS`-Liste enthalten ist (alle von der Lobby ausgegebenen Relays), leitet das Gateway die Verbindung weiter und andere Pfade werden abgelehnt. Der Browser kann kein Weiterleitungsziel angeben. Weitere Informationen zu Bereitstellungsmethoden und Einschränkungen finden Sie unter [Gateway-Hinweise](../tools/wasm/gateway/README.zh-CN.md).

`/v1/*` Der Proxy behält die vorhandene Methode, den Pfad, die Autorisierung und die Anforderungsheader bei, die gesendet werden, wenn sich das Spiel anmeldet ((`Vera-Version`, `Vera-Build`, `Vera-Quick-Match`, `Vera-Host-Handover`, `Vera-Watch-AI`, `Vera-Language` und `Vera-Changes`; siehe [Lobby-Protokoll](lobby-protocol.md#sign-in-headers)), den Anforderungstext, den Statuscode und den Antworttext und analysiert oder schreibt das Spiel nicht neu JSON oder versuchen Sie es im Namen des Clients erneut. Ursprungsübergreifendes CORS wird vom Gateway verwaltet, und die ursprüngliche Lobby muss keine Optionen hinzufügen. Der HTTP-Teil des Gateways verarbeitet den Träger und die Antwort, die das Ticket und den Paketschlüssel enthält, der innerhalb der Vertrauensgrenze der Lobby-Anmeldeinformationen liegt; Die von ihm weitergeleiteten Spiel-Datagramme werden auf Hop-Basis authentifiziert, sind jedoch nicht verschlüsselt. Es erfordert keinen Relay-Signaturschlüssel, protokolliert keine Anmeldeinformationen und liest keine Einzelhandelsressourcen.

## Kundengrenze <a id="客户端边界"></a>

### Steckdosen und Wiederherstellung <a id="socket-和恢复"></a>

[`web_socket.rs`](../src/net/web_socket.rs) ersetzt nur den privaten physischen Socket von `UdpIo` und behält die `LanUdpTransport`-Schnittstelle und die ursprüngliche Protokollwarteschlange bei. `bind` Erstellt nur ein logisches Handle und öffnet WS erst, wenn der ursprüngliche Besitzer die Relay-Gewährung akzeptiert; Das LAN-Menü kann übrigens keine Verbindung zum Remote-Agenten herstellen (`wasm-lan` stellt nur eine Verbindung zur Signalisierung her, siehe oben). Die Sende- und Empfangsendpunkte sind an diese Bewilligung gebunden und verwenden nicht das „letzte Sendeziel“, um auf die Quelle zu schließen.

[`network.js`](../tools/wasm/network.js) Nur Rohbytes werden gepuffert. Das Empfangslimit beträgt 256 Pakete und 256 KiB. Wenn die Warteschlange voll ist, werden neu angekommene Datagramme wie UDP verworfen; der Versand über `bufferedAmount` ist auf 256 KiB begrenzt; Rust verwendet den `MAX_DATAGRAM` des ursprünglichen Codecs. Wird „WouldBlock“ zurückgegeben, wenn keine Verbindung besteht oder ein Senderückstand vorliegt, ist die Protokollwarteschlange weiterhin für Wiedergabesversuche zuständig.

Stellen Sie die Verbindung wieder her, wenn die physische Verbindung fehlschlägt, mit einem Backoff-Limit von 2 Sekunden (Relay beurteilt einen Hop ohne Nachricht für 1,5 Sekunden als offline), löschen Sie die Bytes und Rückrufe der alten Verbindung und benachrichtigen Sie den ursprünglichen Rust-Besitzer, um die Relay-Challenge erneut auszuführen. Die ursprüngliche zuverlässige Warteschlange, die Spielidentität, der unbestätigte Stapel und der Protokollcursor bleiben erhalten. Urlaub wird nicht generiert, wenn die Netzwerkverbindung getrennt ist; Das explizite Beenden folgt weiterhin dem ursprünglichen Bestätigungsprozess. Der Browser verfügt nicht über einen nativen E/A-Pump-Thread, und der geteilte Dienst und die Ereignisschleife der App fördern gemeinsam das Netzwerk.

Die Spielschleife nimmt nur die empfangenen Datagramme zwischen Frames heraus, daher zeichnet `network.js` die Ankunftszeit jeder Nachricht auf und der Socket gibt sie als Empfangszeit an die Relay-Sitzung weiter (Adaptive-Transport-Spezifikation §6.5). Die Frame-Zeit geht nicht in die RTT, Paketverlustbestimmung und JITTERY ein. Wenn der Browser Worker zulässt, erstellt `network.js` inline einen dedizierten Worker, der den WebSocket hält und die Ankunftszeit jeder Nachricht in seinem eigenen Thread aufzeichnet, sodass lange Frames im Seitenthread den Zeitstempel nicht verzögern; Der Worker verschiebt nur Bytes und meldet den Senderückstand, und alle Obergrenzen, Wiederverbindungs- und Routingregeln sind weiterhin `network.js`. Wenn kein Worker vorhanden ist, wird der Socket im Seitenthread geöffnet. Das Protokoll selbst, seine Sendungen und Heartbeats laufen weiterhin im Seitenthread. Die Browser-Relay-Sitzung markiert diesen Hop auch als Streaming (`ClientSession::use_stream_transport`): Auf WebSocket wird die Upstream-Kopie des Paketverluststatus erst nach dem Originalpaket in die Warteschlange gestellt, sodass sie nicht mehr gesendet wird; Daten, die vom Gateway verworfen wurden oder im UDP-Segment verloren gingen, werden durch die erneute RTO-Übertragung wiederhergestellt. Die Downlink-Strategie des Relays bleibt unverändert.

### Lobby-Aktuator <a id="大厅执行器"></a>

[`http.rs`](../src/app/shell_wol/live_service/http.rs)s `serial_driver!` behält eine Kopie des seriellen Kontrollflusses bei: native wird in die ursprüngliche Synchronisationsfunktion und das Blockieren von ureq erweitert, und der Browserzweig wird in asynchrone Funktionen erweitert; `platform_await!` bestimmt nur das Plattform-Warteformular. Es gibt keine Einführung von asynchronen Executoren auf dem Desktop, kein Kopieren eines anderen Satzes von Token, Cursorn, Active_Match, Batch-Deduplizierung, Wiederaufnahme oder Bereinigung von Zustandsmaschinen.

Browser-E/A erfolgt bei [`http/browser.rs`](../src/app/shell_wol/live_service/http/browser.rs) und [`lobby.js`](../tools/wasm/lobby.js). Hauptkontrollanforderungen werden weiterhin seriell ausgeführt und Übersetzungen werden unabhängig voneinander geplant. Vorhandene Request/Response-, Kartenübertragungs- und Raumreduzierer werden weiterhin wiederverwendet. Jeder Lobbybesuch verfügt über ein unabhängiges Abrufanforderungshandle. Die Anfrage wird storniert und der Rückruf wird freigegeben, wenn sie zurückgezogen wird, und nachfolgende Besuche können nicht geschrieben werden. Zeitüberschreitungen bei der HTTP-Aufbewahrung, Beschränkungen der Antwortgröße, keine Cookies, keine Weiterleitungen und Rohfehlerzuordnung.

Laden Sie die Karte herunter und verwenden Sie das Verifizierungs- und Cache-Kontingent von `map::source` erneut. Nur der Browser-Netzwerkzweig verbindet Festplattenvorgänge mit dem vorhandenen Speicherdateisystem, schreibt nach vollständiger Überprüfung atomar und verwendet weiterhin `/saves` für die Persistenz. Die aktive Karte bleibt durch die gemeinsame Lease erhalten und kann erst entfernt werden, wenn der letzte Verbraucher freigegeben wird. Der Desktop verwendet weiterhin die ursprüngliche Dateisperre und den temporären Dateifreigabeprozess.

### Beim Laden wird eine Ereignisschleife erzeugt <a id="加载期间让出事件循环"></a>

Das Online-Laden ist bereits im Browser-Netzwerkzweig `FreshMapLoadJob` Fortsetzung verfügbar. `LoadingNetworkService::milestone` Nachdem Sie das Netzwerk einmal versorgt haben, verzögern Sie den ACK-Entleervorgang, bis die Pumpe anschließend geladen wird. Das gleiche `LanService` spart die Wartezeit und kopiert nicht die Transport- oder zuverlässige Warteschlange.

Beim Warten werden immer noch die ursprünglichen Grenzen „Warteschlange überschreitet 5“ und 240 Wall-Buckets verwendet. Kontinuierliche Meilensteine ​​setzen bestehende Fristen nicht zurück und Timeouts fälschen keine ACKs. Diese Wartezeit wird wiederhergestellt, bevor nachfolgende Ladephasen, die Anzeigevorbereitung und die endgültige Installation sowie Lobby- und Lademeldungen bearbeitet werden. Nachdem der Browser das segmentierte Laden abgeschlossen hat, durchläuft er immer noch die ursprünglichen Remote-Fortschritts- und Startbarrieren und kann den ersten Simulationsrahmen nicht vorantreiben, ohne die Vorbereitung zu überspringen. Der Desktop behält das ursprüngliche synchrone Laden, den 20-ms-Ruhezustand und die ursprünglichen Thread-Pfade bei.

Die entsprechenden Eigentümer sind [`lan_service/loading.rs`](../src/app/lan_service/loading.rs) und [`loading/pump.rs`](../src/app/loading/pump.rs). Was sich hier ändert, ist die Browserplanung. Die ursprüngliche Regellesung, die Initialisierungssequenz, die Simulationsmathematik und der RNG werden als Anpassungsziele nicht verändert.

## Authentifizierung und Einschränkungen <a id="验证和限制"></a>

Richtungskontrolleingang:

```sh
node --test tools/wasm/tests/*.test.cjs
npm --prefix tools/wasm/gateway ci
npm --prefix tools/wasm/gateway test
python3 -m unittest tools.tests.test_wasm_build
```

Die Rust-Validierung besteht `python3 -m tools.cargo_run -- test -p <crate> --lib <filter>` und deckt betroffenes Netz, HTTP, geladene Module und direkte Verbraucher ab. Einzelhandelsbezogene Verifizierungseinstellungen `VERA20K_REQUIRE_RETAIL_INI=1`; Das Laden von Änderungen erfordert auch das Laden der `--profile fast` Einzelhandelskarte. Ändern Sie das Python-Tool, um das für das Projekt erforderliche `python -m tools.run_tests` zu implementieren. Betrachten Sie Kompilierung oder JS-Mock-Tests für eine einzelne Plattform nicht als Validierung für andere Plattformen oder echte Spiele.

Vor der Veröffentlichung müssen Sie die nativen Standardeinstellungen native `wasm`, native `wasm-net`, WASM `wasm` bzw. WASM `wasm-net` überschreiben. Überprüfen Sie die Produkte, nachdem die Umgebungsvariable des Agenten geändert wurde, und bereinigen Sie das Netzwerkpaket, wenn Sie wieder zum eigenständigen Paket wechseln. Gateway-Integrationstests decken echte HTTP/WS/UDP-Nachrichtenbytes, Grenzen, Quellports, Portfreigaben und Ablehnungspfade ab.

Das eigentliche Dual-Client-Komplettspiel, die gleiche übermittelte Frame-Zusammenfassung zwischen dem Browser und dem unveränderten Desktop, das Aufholen nach vorübergehender Trennung, klares Beenden und Neustarten sind weiterhin notwendige Betriebsabnahmen. Nur durch diese Prozesse können Sie die Netzwerkspielbarkeit beanspruchen; Ein erfolgreicher Build oder ein UDP-Echo reichen nicht aus, um sie zu beweisen. Die Verifizierungsergebnisse werden mit den Lieferanweisungen gemeldet. In diesem Dokument werden keine Laufprotokolle gespeichert.

Beide Enden des Verbindungstests müssen über denselben Quellcode und dieselbe Funktionssammlung verfügen: Die vorhandene Build-Identität umfasst alle Cargo-Funktionen mit Ausnahme der Testgruppe und des Thread-Pools (`wasm-threads`, siehe [Build-Prüfungen](Networking.md#build-check)). Diese Lösung lockert diese Überprüfung nicht; Das Desktop-Testende, das dem Browser-Netzwerkpaket entspricht, sollte mit `--no-default-features --features wasm-net` erstellt werden und die native Netzwerkimplementierung sollte weiterhin ausgewählt sein. Es kann nicht direkt davon ausgegangen werden, dass das bestehende alte Desktop-Installationspaket im neuen Build enthalten sein wird.

Diese Runde bietet Zugriff auf bestehende Online-Kämpfe und optionales Inter-Browser-LAN (siehe oben). Es bietet keine Web-LAN-Interoperabilität mit dem Desktop, keiner IP-Direktverbindung, CnCNet, neuen Protokollen, zufälliger Kartengenerierung oder Wiederaufnahme der Simulation nach dem Aktualisieren der Seite. Die Drosselung des Browser-Hintergrunds, langfristige Synchronisierungsressourcenvorgänge und die Blockierung des WS-Warteschlangenkopfes müssen weiterhin auf dem realen Computer beobachtet werden. Die ursprüngliche Wiederherstellungsgrenze für den Neustart des Relay-Prozesses bleibt unverändert. 30 Protokollquellen bedeuten nicht, dass der Browser das Leistungsziel von 30 Personen und 20.000 Einheiten erreicht hat.
