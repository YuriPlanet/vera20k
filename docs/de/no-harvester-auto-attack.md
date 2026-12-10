---
layout: default
title: "Kein Auto-Angriff auf Sammler"
lang: de
---

# Kein Auto-Angriff auf Sammler

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Mit aktiviertem „Kein Auto-Angriff auf Sammler“ wählen Einheiten, Verteidigungen,
Hunter Seeker und Hijacker nie von selbst einen Sammler als Ziel. Anders als beim
Sammler-Waffenstillstand nehmen Sammler weiterhin Schaden: Ein Spieler kann einen
Angriff auf sie befehlen, ein Treffer auf etwas daneben verletzt sie, und eine
Einheit, die ein Sammler beschießt, erwidert das Feuer wie immer. Der
Sammler-Waffenstillstand bleibt wie im Original, wo Sammler überhaupt keinen
Schaden durch Explosionen nehmen.

Er ist standardmäßig aus. Im Gefechtsbildschirm **Spieloptionen** drücken und
**Kein Auto-Angriff auf Sammler** anhaken; `[Skirmish] NoHarvesterAutoAttack=`
in VERA.INI und jede gespeicherte Aufstellung behalten ihn. Ein LAN- oder
Onlineraum spielt die Einstellung des Hosts auf der ersten Seite der
Spieloptionen des Raums; Räume speichern sie nicht. Kampagnenmissionen und
Quick Match spielen ohne sie, und der Netzwerkkampf des Launchers
(`tools/spawn`) hat keinen Schlüssel dafür. Ein Speicherstand und ein Replay
behalten die Einstellung, mit der ihr Match begann.

Die Option verschont den War Miner und den Chrono Miner (`Harvester=yes`),
Yuris Slave Miner bis zur Entfaltung (`Enslaves=`) und seine Sklaven
(`Slaved=yes`), befreit oder nicht. Das ist mehr, als der Sammler-Waffenstillstand
verschont: Dessen Zielsuche liest nur die Liste `[General] HarvesterUnit=`
(War Miner und Chrono Miner), und sein Hunter Seeker nur `Harvester=yes`.

## So funktioniert es

VERA prüft die Option an drei automatischen Auswahlen und setzt nie das
Waffenstillstandsbit der Szene (`0x800`):

- das Kandidatentor der Zielsuche, an der Stelle des Waffenstillstands in
  `TechnoClass::Evaluate_Candidate` `0x006F8009..0x006F8047`
  (`sim/combat/greatest_threat.rs`), das jede automatische Auswahl einer
  Einheit, eines Gebäudes oder einer Verteidigung durchläuft;
- die Auswahl des Hunter Seeker, neben dem Originaltor des Waffenstillstands
  `0x004CFFB1..0x004CFFD6`, die VERA als Ares'
  `TechnoExt::AcquireHunterSeekerTarget` spielt (`sim/hunter_seeker.rs`);
- die Suche eines Hijackers nach dem nächsten zu übernehmenden Fahrzeug,
  Ares' `TechnoExt::FindHijackTarget` `0x10046950` (`sim/vehicle_theft.rs`),
  die ein Teamskript startet. Der eigene Befehl eines Spielers, einen Sammler
  zu entführen, nimmt ihn weiterhin.

Das Überspringen von Flächenschaden beim Waffenstillstand in `DamageArea`
`0x00489710..0x00489759` bleibt aus, daher verletzt Splash Sammler. Gegenfeuer
braucht keine Sonderbehandlung: `ShouldRetaliate` `0x007087C0` hat keine
Waffenstillstandsprüfung, und eine Einheit, die erwidert, setzt ihr Ziel ohne die
Suche.

`ScenarioSession` besitzt, was das Match spielt: `no_harvester_auto_attack`
liest `GameOptions::no_harvester_auto_attack` nur dort, wo die Szene die
Optionen ihres Raums spielt (`RulePolicy::uses_room_options`), und
`no_harvester_auto_attack_spares` sagt, welche Objekte die drei Auswahlen
auslassen. Der Desync-Hash fügt die Option nur hinzu, solange sie an ist.

Online sendet das Spiel des Hosts sie als
`launch.options.no_harvester_auto_attack`, `true` oder ausgelassen
([Lobby-Protokoll](lobby-protocol.md)), und im LAN als
`body.room.options.no_harvester_auto_attack`. Was ein älteres Spiel oder eine
ältere Lobby damit macht, steht in
[Verhalten und Besitz im Mehrspielermodus](Networking.md#room-rules).
