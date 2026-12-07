---
layout: default
title: "Optionales Phobos DigitalDisplay"
lang: de
---

# Optionales Phobos DigitalDisplay

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Phobos-Feature wird in jedem Build kompiliert und spielt nur, wenn der Regelschalter an ist. Es registriert `[DigitalDisplayTypes]` und zeigt numerische Einheiteninformationen in der Nähe der Gesundheitsleiste an. Das Feature folgt Phobos `DigitalDisplayTypeClass` (`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`) und `TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay` (`src/Ext/Techno/Body.Visuals.cpp`), die innerhalb von `TechnoClass::DrawHealthBar` an den Hooks `0x6F65D1` (Gebäude) und `0x6F683C` (Mobile) laufen. Die Wertezuordnung befindet sich in `sim::digital_display`; Positionierung, Sichtbarkeit und Zeichnen liegen in `app::presentation::digital_display`.

Mit Retail-Daten fehlt der Abschnitt, der Katalog bleibt leer und das Standardspiel bleibt unverändert; jeder Phobos-Schlüssel hier (ein `[DigitalDisplayTypes]`-Eintrag, ein `HealthBar.*`-Schalter oder ein Schildschlüssel) schaltet `RuleSet::phobos()` ein. Der separate Client-Schalter muss ebenfalls an sein:

```ini
; RA2MD.INI [Phobos], imported once into VERA.INI by the profile loader
[Phobos]
DigitalDisplay.Enable=yes
```

Der Schalter wird beim Start aus dem Spielerprofil gelesen (`VERA.INI`, beim ersten Start von `RA2MD.INI` gesetzt) und ist standardmäßig auf `no` eingestellt. Eine Änderung erfordert einen Neustart, da Phobos einmal pro Start `RA2MD.INI` liest.

```ini
[DigitalDisplayTypes]
0=SOMEDIGITALDISPLAYTYPE

[AudioVisual]
Buildings.DefaultDigitalDisplayTypes=          ; List of DigitalDisplayTypes
Infantry.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Vehicles.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Aircraft.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise=true      ; boolean

[SOMEDIGITALDISPLAYTYPE]
InfoType=Health                 ; Health|Shield|Ammo|MindControl|Spawns|Passengers|
                                ; Tiberium|Experience|Occupants|GattlingStage|ROF|
                                ; Reload|SpawnTimer|GattlingTimer|ProduceCash|
                                ; PassengerKill|AutoDeath|SuperWeapon|IronCurtain|
                                ; TemporalLife|FactoryProcess
InfoIndex=0                     ; integer
Offset=0,0                      ; x,y
Offset.ShieldDelta=             ; x,y
Align=right                     ; left|center/centre|right
Anchor.Horizontal=right         ; left|center/centre|right
Anchor.Vertical=top             ; top|center/centre|bottom
Anchor.Building=top             ; top|lefttop|leftbottom|bottom|rightbottom|righttop
Percentage=false                ; boolean
HideMaxValue=                   ; boolean; unset means yes for Infantry
VisibleToHouses=all             ; none|owner/self|allies/ally|team|enemies/enemy|
                                ; neutral|all
VisibleToHouses.Observer=true   ; boolean
VisibleInSpecialState=true      ; boolean
ValueScaleDivisor=              ; integer; unset means 1, or 15 with ValueAsTimer
ValueAsTimer=false              ; boolean
ShowType=cursorhover,selected   ; cursorhover|selected|idle|all
Text.Color=0,255,0              ; r,g,b
Text.Color.ConditionYellow=255,255,0
Text.Color.ConditionRed=255,0,0
Text.Background=false           ; boolean
Shape=                          ; .shp filename; unset draws game-font text
Palette=palette.pal             ; .pal filename for Shape
Shape.Spacing=                  ; x,y; unset means 4,-2 for buildings, 4,0 otherwise
Shape.PercentageFrame=false     ; boolean

[SOMETECHNO]
DigitalDisplay.Disable=false    ; boolean
DigitalDisplayTypes=            ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise= ; boolean; unset inherits [AudioVisual] (true)
HealthBar.Permanent=false       ; boolean; health bar and idle displays stay on
HealthBar.Permanent.PipScale=false ; boolean; idle permanent scale pips and group number
HealthBar.Hide=false            ; boolean; hide health bar, shield bar, digital display and building select box
HealthBar.HidePips=false        ; boolean; hide health pips on buildings and mobiles
```

## Wertquelle

`sim::digital_display::values_for_display` ist der einzige Eigentümer der Zuordnung von einem Infotyp zu `(value, maximum)`; es liest nur den beibehaltenen Zustand. Die Präsentation überspringt eine Anzeige, wenn der Wert negativ oder das Maximum nicht positiv ist, passend zu Phobos.

- Health liest den Zustand der Entität und das `Strength` des Typs. `DigitalDisplay.Health.FakeAtDisguise` ersetzt das Maximum durch `Strength` des verschleierten Typs und skaliert den aktuellen Wert, wenn der Betrachter nicht mit dem Eigentümer verbündet ist.
- Shield liest die Phobos-Schildpunkte und gibt `Strength` ein; ein kaputter, nicht wiederauflebender Schild zieht nichts. Die Schildkette wird in jedem Build kompiliert und nutzt denselben Laufzeitschalter `RuleSet::phobos()` wie diese Seite.
- Munition, Passagiere, Tiberium, Insassen und Erfahrung lesen die vorhandenen Munitions-, Fracht-, Lager-, Garnisons- und Veteranenbesitzer (`VeteranRatio * Cost`, mit dem Doppelten als Maximum).
- MindControl liest die Zählung des Capture-Managers und `MaxControlNodes`.
- Spawns liest lebendige/angedockte/startende Zählungen. Der Start ist aktiv, jedoch nicht angedockt, die Kategorie Phobos `CountLaunchingSpawns`. SpawnTimer scannt die `Regenerating` Slots und behält die kleinste verbleibende Zeit ungleich Null bei.
- GattlingStage/GattlingTimer liest den gemeinsamen Gattling-Status und die `WeaponStages` Schwellenwerte des Typs (Elite-Stufentabelle, wenn Elite).
- ROF und Reload lesen die Wiederbewaffnungs- und Munitions-Nachlade-Timer. Das Neuladen fällt auf `Reload=`/`EmptyReload=` zurück, wenn der Timer keine Dauer hat.
- ProduceCash, SuperWeapon, IronCurtain und FactoryProcess können nur gebaut werden. SuperWeapon wählt `SuperWeapon`, `SuperWeapon2` oder die Ares-`SuperWeapons=`-Liste von `InfoIndex` aus und liest dann den Lade-Timer des Besitzers.
- TemporalLife liest `WarpRemaining` aus dem zeitlichen Glied des Kettenkopfes und verwendet `Strength * 10` als Maximum.
- `PassengerKill` liest den laufenden `PassengerDeletion.Rate=`-Countdown; `AutoDeath` liest `AutoDeath.AfterDelay=` bei laufender Uhr, sonst den aktuellen und maximalen Munitionsstand bei `AutoDeath.OnAmmoDepletion=yes`. Eine Zeile fehlt, solange ihre Kette keinen anzeigbaren Zustand hat.

## AutoDeath und PassengerDeletion

Beide Spielketten werden in jedem Build kompiliert. Ihre Typschlüssel laufen durch den Phobos-Reader, daher öffnet jeder von ihnen auch `RuleSet::phobos()`.

`AutoDeath.Behavior=` (`Ext/Techno/Body.Update.cpp:138-255`) läuft in `TechnoExt::OnEarlyUpdate` nach `ApplyMindControlRangeLimit`. Die Reihenfolge ist: Limbo-Gate, ein gesetztes `ShouldBeDead`, leere Munition bei `AutoDeath.OnAmmoDepletion=yes`, ein positiver `AutoDeath.AfterDelay=`-Countdown, dann `PlayerPowerState`, `PlayerMoney.Max/Min`, `TechnosDontExist` und `TechnosExist`. Der erste Besuch startet den Countdown auch dann, wenn ein früherer Test bereits tötet. `kill` fügt dem Objekt selbst `C4Warhead`-Schaden zu; `sell` führt den gewöhnlichen Verkauf aus; `vanish` entfernt es nach dem Spawnen eines Eintrags aus `AutoDeath.VanishAnimation=`. Das erste erfolgreiche Unlimbo registriert ein typisiertes Objekt in `ScenarioExt::AutoDeathObjects` (`Ext/House/Hooks.cpp:185-207`); jeder BombList-Schritt besucht jedes registrierte Objekt, das nicht in Logik ist (`Ext/Scenario/Body.cpp:101-110`). UnInit, eine Typkonvertierung ohne das Verhalten und der vollendete Tod entfernen die Registrierung. `OnOwnerChange` setzt den Tod über `TechnoClass::Captured` (`Ext/House/Hooks.cpp:210-258`), und ein Besitzerwechsel des Transports mit `AllowLimboed=no` hebt ihn auf.

`PassengerDeletion.Rate=` (`Ext/Techno/Body.Update.cpp:261-448`) läuft in `TechnoExt::OnEarlyUpdate` vor `ApplyMindControlRangeLimit`. Limbo pausiert den Countdown immer; Deaktivierung und EMP pausieren ihn, sofern `PassengerDeletion.UnderEMP=yes` nicht gilt. Ein abgelaufener Countdown löst den letzten zulässigen Passagier in Fracht-Reihenfolge, spielt `ReportSound=`, spawnt `Anim=`, erstattet `Soylent`-Credits und wählt den Gunner neu. `Rate.SizeMultiply` rundet `Size` des Passagiers halb auf; `UseCostAsRate` nutzt `Cost * CostMultiplier`, begrenzt durch `CostRateCap`.

```ini
[SOMETECHNO]
AutoDeath.Behavior=               ; kill|vanish|sell; unset deaktiviert
AutoDeath.AfterDelay=0            ; integer; 0 bedeutet kein Countdown
AutoDeath.OnAmmoDepletion=false   ; boolean
AutoDeath.PlayerPowerState=none   ; none|full/normal|low/consumer
AutoDeath.PlayerMoney.Max=-1      ; integer; -1 schaltet die Grenze aus
AutoDeath.PlayerMoney.Min=-1      ; integer; -1 schaltet die Grenze aus
AutoDeath.TechnosExist=            ; TechnoType-Liste
AutoDeath.TechnosExist.Any=yes     ; boolean; no verlangt alle genannten Typen
AutoDeath.TechnosExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosExist.AllowLimboed= ; boolean; unset nutzt [CombatDamage]
AutoDeath.TechnosDontExist=        ; TechnoType-Liste
AutoDeath.TechnosDontExist.Any=no  ; boolean; no verlangt, dass keiner existiert
AutoDeath.TechnosDontExist.Houses=owner ; AffectedHouse
AutoDeath.TechnosDontExist.AllowLimboed= ; boolean; unset nutzt [CombatDamage]
AutoDeath.OnOwnerChange=no         ; boolean; Master für beide Richtungen
AutoDeath.OnOwnerChange.HumanToComputer= ; boolean; unset nutzt den Master
AutoDeath.OnOwnerChange.ComputerToHuman= ; boolean; unset nutzt den Master
AutoDeath.OnOwnerChange.IgnoreRevertOnExit= ; boolean; unset nutzt [CombatDamage]
AutoDeath.AllowLimboed=             ; boolean; unset nutzt [CombatDamage]
AutoDeath.VanishAnimation=          ; AnimType-Liste

PassengerDeletion.Rate=0            ; integer; 0 deaktiviert die explizite Rate
PassengerDeletion.Rate.SizeMultiply=yes ; boolean
PassengerDeletion.UseCostAsRate=no   ; boolean
PassengerDeletion.CostMultiplier=1.0 ; float
PassengerDeletion.CostRateCap=       ; integer; unset bedeutet keine Grenze
PassengerDeletion.AllowedHouses=all  ; AffectedHouse
PassengerDeletion.DontScore=no       ; boolean
PassengerDeletion.Soylent=no         ; boolean
PassengerDeletion.SoylentMultiplier=1.0 ; float
PassengerDeletion.SoylentAllowedHouses=enemies ; AffectedHouse
PassengerDeletion.DisplaySoylent=no   ; boolean
PassengerDeletion.DisplaySoylentToHouses=all ; AffectedHouse
PassengerDeletion.DisplaySoylentOffset=0,0 ; x,y Pixel
PassengerDeletion.ReportSound=        ; Soundname
PassengerDeletion.Anim=               ; AnimType-Liste
PassengerDeletion.UnderEMP=no          ; boolean

[CombatDamage]
AutoDeath.AllowLimboed=true
AutoDeath.TechnosExist.AllowLimboed=false
AutoDeath.TechnosDontExist.AllowLimboed=false
AutoDeath.OnOwnerChange.IgnoreRevertOnExit=false
```

`AutoDeath.Behavior=` allein zeichnet daher nichts: Uhr, Munitionszeile oder Tod erscheinen erst, wenn der Typ auch `AfterDelay`, `PlayerPowerState`, `PlayerMoney.*` oder eine Techno-Liste setzt.

## Position und Zeichnung

- Mobile Positionen verwenden `GetFootSelectBracketPosition`: ein 8-Pip-Infanterie- oder 17-Pip-Mobilrechteck, dann `Anchor.Horizontal`/`Anchor.Vertical`. Gebäude verwenden `GetBuildingSelectBracketPosition`: die projizierte Dimension2-Kante und den Sechseckscheitelpunkt von `Anchor.Building`.
- `PixelSelectionBracketDelta` und `BracketDelta` des Schildtyps gelten für beide Zweige. `Offset`, dann `Offset.ShieldDelta` (oder die Standardeinstellung des Schild-Infotyps `0,-10`), dann folgen die Gebäudeanpassungen `Top`/`LeftTop`.
- `HealthBar.Hide=` kehrt bei `0x6F64A9` zurück, vor den Gesundheits-Pips, der Schildleiste, beiden DigitalDisplay-Hooks und der Auswahlhalterung des Gebäudes; ein Typ damit zeigt keine Gesundheitsleiste, keine zugelassene Anzeige und keine Halterung. `HealthBar.HidePips=` überspringt die Gesundheits-Pips von Gebäuden und Mobilen, nach der Schildleiste und den DigitalDisplay-Hooks, daher bleiben Schildleisten und Anzeigen erhalten. Ein permanentes `HealthBar.Permanent=`-Objekt im Leerlauf behält seine Gesundheits-Pips; ohne `HealthBar.Permanent.PipScale=` blendet es die zusätzlichen Scale-Pips und die Gruppennummer aus, mit ihm zeigt es sie wieder.
- Der Text verwendet GAME.FNT, `FullShadow`, einen optionalen schwarzen Hintergrund und das grün/gelb/rote `Text.Color`-Triplett, ausgewählt durch das Gesundheitsverhältnis. Der obere Anker subtrahiert die native Texthöhe von 12 Pixel plus 4 Pixel, wenn ein Schild vorhanden ist.
- `Shape=` Ziffern verwenden rohe (nicht zentrierte) SHP-Zeichnungen. Ziffern sind die Frames 0-9 (grün), 10-19 (gelb) und 20-29 (rot); Trennzeichen beginnen am 30/32/34. Bei der rechten Ausrichtung werden die Reihenfolge und der Abstand der Zeichen umgekehrt, wie es bei Phobos der Fall ist. `Shape.PercentageFrame=yes` zeichnet stattdessen einen aus dem Verhältnis zugeordneten Frame. Der Katalog behält jedes nichtleere `Shape=` in Durchgangsreihenfolge, und der Loader versucht den neuesten Namen zuerst; eine später fehlende Datei behält so das frühere Bild, passend zum beibehaltenen `SHPStruct*` von Phobos. Erst wenn nichts lädt, greift die Anzeige auf Text zurück.

## Wo VERA20K es besitzt

- `rules/digital_display.rs` – der `[DigitalDisplayTypes]` Katalog, Enum-Schreibweisen, Standardwerte und `[AudioVisual]` Globals.
- `rules/object_type.rs` – `DigitalDisplayTypes=`, `DigitalDisplay.Disable=`, `DigitalDisplay.Health.FakeAtDisguise=`, `HealthBar.Permanent=`, `HealthBar.Hide=`, `HealthBar.HidePips=` und `HealthBar.Permanent.PipScale=`.
- `rules/native_processing.rs` / `rules/ruleset.rs` – geordnetes Lesen pro Durchgang, unveränderliche Projektion, Konfigurations-Hash und Listenauflösung. Der Katalog wird in jedem Build gelesen; seine über den Phobos-Reader gelesenen Schlüssel schalten den Laufzeitschalter ein.
- `sim/digital_display.rs` – die schreibgeschützte Wertprojektion.
- `app/presentation/digital_display.rs` – CanShow, Anker, Formatierung und Text-/SHP-Ausgabe.
- `app/presentation/render/*` – Status-Run-Transport und die Schriftart-/benutzerdefinierten SHP-Materialien; `render/selection_overlay.rs` lädt die benutzerdefinierten SHPs einmal pro Spiel.
- `app/persistence/phobos_settings.rs` – der `[Phobos]` Client wechselt.
- `app/presentation/ui_overlays.rs` – die Gebäude-Gesundheitsleistengeometrie, die Fußauswahlhalterung, die `HealthBar.Permanent=`-Zulassung und die drei Sichtbarkeitsschalter der Gesundheitsleiste, gemeinsam mit den Gesundheits- und Schildleisten.
- `rules/phobos_shields.rs` / `sim/shield.rs` – der `[ShieldTypes]`-Katalog, Schildzustand, Schadensabsorption, Persistenz und Hash. Beide werden in jedem Build kompiliert und über `RuleSet::phobos()` gesteuert.
- `rules/phobos_auto_death.rs` / `sim/auto_death.rs` – AutoDeath-Einstellungen, `ShouldBeDead`, Countdown und Szenario-Sweep.
- `rules/phobos_passenger_deletion.rs` / `sim/passenger_deletion.rs` – Passagier-Countdown, Löschung, Soylent-Erstattung, Gunner-Neuwahl und Effekte.

DigitalDisplay selbst fügt keinen Simulationsstatus hinzu: Es besteht aus Regeln plus Zeichnung. Die gelesenen Schildpunkte gehören dem getrennten Schild-Eigentümer, der seinen Zustand speichert und hasht. Der DigitalDisplay-Katalog, die `[AudioVisual]`-Standardlisten und jede Bindung pro Typ werden nur dann unter `phobos-digital-display-v1` gehasht, wenn ein DigitalDisplay-Wert verfasst wurde, der eine Anzeige ändern kann. Die vier `HealthBar.*`-Schalter werden unter `phobos-health-bar-v1` gehasht, Schildtypen und Bindungen unter `phobos-shield-types-v1`; Standardspiele behalten ihren alten Digest. AutoDeath- und PassengerDeletion-Einstellungen werden nur dann unter `phobos-auto-death-v1` und `phobos-passenger-deletion-v1` gehasht, wenn ein Typ sie verfasst; ihre Objekt-Timer und Latch-Zustände unter `phobos-auto-death-timer-v1`, `phobos-should-be-dead-v1` und `phobos-passenger-deletion-timer-v1`, die Registrierungsliste unter `phobos-auto-death-objects-v1`.

## Reste

- Die permanente Zulassung nutzt VERAs Gesundheitsleisten-Gate weiter und bildet nicht jede Verzweigungsreihenfolge bei `0x6F5E37` nach. Die sichtbaren Folgen, die die Quelle festlegt, stimmen: Eine permanente Leiste überlebt den Leerlauf, die native Shroud-Prüfung läuft weiter, und die Disguise-Prüfung wird wie beim Quellensprung umgangen.
- `AutoDeath.OnOwnerChange.IgnoreRevertOnExit` erreicht seinen Revert-Zweig nur über Phobos `Passengers.SyncOwner` (`Ext/Techno/Hooks.Transport.cpp`); VERA besitzt keinen SyncOwner-Eigentümer, daher ist dieser Latch derzeit immer false. Die übrigen Besitzerwechsel-Schlüssel sind aktiv.
- Phobos-Limbo-Liefergebäude von Superwaffen registrieren sich beim Ausliefern in `ScenarioExt::AutoDeathObjects` und starten ihren Countdown (`Ext/SWType/FireSuperWeapon.cpp:161-168`); VERA besitzt keinen Limbo-Liefer-Superwaffen-Eigentümer, daher fehlt diese Registrierung mit ihm.
- `PassengerDeletion` erstattet über VERAs `Simulation::house_cost_factors`. Der eingeschränkte Phobos-Fabrikplant-Multiplikator gehört in Phobos zu diesem Eigentümer, hat in VERA aber noch keinen; ein Haus mit eingeschränktem Plant kann bis zu dessen Landung anders erstatten.
- VERA hat keinen Foot-Auswahlbox-Eigentümer zum Gates: Phobos `0x6D9076` wendet `HealthBar.Hide` auch auf eine gewählte mobile Einheit an; die Gebäudeauswahlbox folgt bereits, mobile Einheiten zeichnen in VERA aber keine eigene Box.
- Nur Ares-`SuperWeapons=`-Namen sind nur in einem Spiel verfügbar, das nach der Ares-Art ([Ares](ares.md)) gelesen wird. `InfoIndex` 3+ zieht in keinem anderen Spiel ein Unentschieden.
- Tiberiumbeträge summieren den `Value=` jedes ganzen Lagerballens aus VERAs `Storage`-Besitzer; native Float-Slots und gemischte Bruchteilbestände fehlen weiterhin.
- Der `VisibleToHouses`-Standard des Konstruktors ist `All`. Die mitgelieferte Phobos-Dokumentation zeigt in ihrem Beispiel `owner`, aber der Quellkonstruktor ist hier maßgeblich.
- Benutzerdefinierte `Shape=`-Frame-Ursprünge werden wie gespeichert (nicht zentriert) angewendet und entsprechen `BlitterFlags::None`; eine für zentrierte Zeichnungen erstellte Form kann anders aussehen.
- `ValueAsTimer` Formtrenner verwenden den Zeichenrahmen `%`: Phobos `ShapeTextPrinter::SignSequence` hat kein `:` und die Basis des zusätzlichen Frames wird nach Gesundheitsfarbe und nicht nach Symbol ausgewählt. Eine Form, die ein separates `:`-Band aus dem UI-Dokument reserviert, wird es nicht zeichnen. Für diese Eigenart ist die Quelle des Dokuments maßgeblich.
