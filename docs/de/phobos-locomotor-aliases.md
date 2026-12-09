---
layout: default
title: "Optionale semantische Aliase für den Locomotor von Phobos"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale semantische Aliase für den Locomotor von Phobos

Dieses Phobos-Merkmal ist in jedem Build portiert: `Locomotor=` kann eine
Bewegungsklasse in Worten statt in einer geschweiften CLSID benennen. Ein
semantischer Alias ist selbst eine Phobos-Eingabe und schaltet Phobos daher
unter der Standardeinstellung Auto für das Spiel ein; eine geschweifte CLSID
bleibt Bestand und schaltet nichts ein. `[General] Phobos=no` oder die
Phobos-Einstellung Off des Spielers lässt den Alias ruhen und den Typ beim
Teleport-Seed des Konstruktors.

```ini
[TANK]                         ; rulesmd.ini / artmd.ini type sections
Locomotor=Drive                ; instead of {4A58CF27-E899-11EC-B909-0800200C9A66}
```

Der Alias ist ein Wert ohne führendes `{`, abgeglichen mit ASCII ohne Berücksichtigung der Groß- und Kleinschreibung, im gemeinsamen Resolver, den jeder TechnoType- und WarheadType-Lesevorgang verwendet (Phobos `Utilities/TemplateDef.h`, `read<CLSID>`):

| Alias | Bewegungsklasse |
| --- | --- |
| `Drive` | Standard-Bodenfahrzeuge (die Basislinie der Bodenbewegungsfahrzeuge) |
| `Mech` | Bodenbewegung mit allmählicher Drehung und Schritten in der Zellmitte |
| `Walk` | Infanterie-Bodenbewegung |
| `Hover` | schwebende Fahrzeuge (Robot Tank, Hover MLRS) |
| `Rocket` | erzeugte Raketen (V3, Dreadnought) |
| `Fly` | echte Flugzeuge (Harrier) |
| `Teleport` | Chronowerk (sofortige Verschiebung) |
| `Jumpjet` | Jumpjet-Schwebeflug (Rocketeer, Kirov), nicht `Fly` |
| `Ship` | Marineschiffe |
| `Tunnel` | unterirdische Bewegung (`TunnelLocomotionClass`, [ares-subterranean.md](ares-subterranean.md)) |

CLSIDs in geschweiften Klammern funktionieren weiterhin unverändert und ein Wert in geschweiften Klammern wird niemals als Alias behandelt. DropPod hat keine VERA-Bewegungsart, daher werden sein Alias und seine CLSID beide in nichts aufgelöst. `Chrono` ist kein Alias; es behält den Teleport-Konstruktor-Seed.

## Wo VERA20K es besitzt

- `rules/locomotor_type.rs`: `kind_from_clsid` versucht zuerst die CLSID-Tabelle,
  dann `kind_from_alias` in jedem Build. TechnoType- und Warhead-Lesevorgänge
  teilen sich diesen Resolver, sodass beide Seiten die gleichen Schreibweisen
  akzeptieren und das Alias-Merkmal erfassen.
- `rules/phobos_switch.rs`: ein erfolgreicher Alias vermerkt die synthetische
  Eingabe `[Locomotor] Alias`, die Phobos unter Auto wie jede andere
  Phobos-Eingabe einschaltet.
- `rules/ruleset/loading.rs`: wenn die Einstellung, `[General] Phobos=no` oder
  das Fehlen anderer Phobos-Eingaben das Spiel aus lässt, stellt der Eigentümer
  die vom Alias gewählten Arten auf den Teleport-Seed des Typkonstruktors
  zurück. Geschweifte CLSIDs tragen dieses Merkmal nie und behalten ihren Wert.
- `src/rules/locomotor_type.rs`, `src/rules/extension_switch_tests.rs`: gezielte
  Tests decken Alias-Schreibweisen, geschweifte CLSIDs, die synthetische
  Phobos-Eingabe, WarheadType-Auflösung und beide Master-off-Antworten ab.

Bei ausgeschaltetem Phobos wird der Alias weiterhin gelesen, aber der Besitzer
setzt die Art auf den Konstruktor-Seed zurück; Retail-Daten enthalten keinen
Alias und lösen daher genau wie zuvor auf.
