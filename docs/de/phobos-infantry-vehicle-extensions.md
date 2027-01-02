# Phobos-Erweiterungen für Infanterie und Fahrzeuge

Diese Seite beschreibt die in diesem Paket portierten Phobos-Schlüssel für
InfantryType und VehicleType. Über `phobos_read` gelesene Schlüssel bleiben
deaktiviert, wenn Phobos nicht aktiv ist.

## Infanterie

- `Slaved.OwnerWhenMasterKilled=` (`suicide`, `master`, `killer`, `neutral`;
  Standard `killer`) bestimmt das Schicksal befreiter Sklaven: `suicide`
  tötet sie über den C4-Warhead ohne Verteidigungsprüfung, `master` behält das
  aktuelle Haus, `neutral` weist sie dem neutralen Haus zu, `killer` behält
  die native Killer-/Fallback-Logik.
- `SlavesFreeSound=` überschreibt den Freilassungssound je Sklaventyp; `none`
  unterdrückt ihn, ungesetzt gilt `[AudioVisual] SlavesFreeSound=`.
- `NotHuman.RandomDeathSequence=` (nullable, Fallback `[General]`, Standard
  `false`) wählt bei `NotHuman=yes` den Tod zwischen Die1 und Die5 per
  Scenario-RNG.
- `OnlyUseLandSequences=` (ART-Image-Abschnitt) lässt Wasseraktionen ihre
  Land-Sequenz behalten und überspringt jede Wasser-Umwandlung, einschließlich
  `SecondaryFireSequenceLandOnly`.
- `PronePrimaryFireFLH=`, `ProneSecondaryFireFLH=`,
  `DeployedPrimaryFireFLH=`, `DeployedSecondaryFireFLH=` überschreiben die
  Mündungskoordinate in kriechender bzw. entfalteter Haltung. `GetBurstFLH`
  wählt zuerst die `Prone`-/`Deployed`-Bursttabellen; die Zustandstabelle
  ersetzt die reguläre `Burst.FLH`-Tabelle auch ohne Einträge, fehlende
  Einträge fallen auf die einfache Zustands-FLH und dann auf die Waffen-FLH
  zurück. Mehrwaffen-Infanterie nutzt `ProneWeapon%dFLH.BurstN` bzw.
  `DeployedWeapon%dFLH.BurstN`, sonst die Primary/Secondary-Schlüssel;
  `Elite`-Präfixe behalten ihre Elite-Tabellen. Burst-Schlüssel werden ab
  `Burst0` fortlaufend gelesen; der erste Index ohne Basis- und Elite-Schlüssel
  beendet die Tabelle der Waffe, und ein nur elitärer Eintrag hinterlässt im
  Basisplatz die Nullkoordinate.
- `Convert.Deploy=` / `Convert.Undeploy=` konvertieren einen Deployer nach
  Abschluss der Deploy-/Undeploy-Sequenz. Hat ein `Deployer=yes`-Infanterist
  `Convert.Deploy=` und eine leere Deploy-Sequenz, konvertiert Mission_Unload
  sofort.

## Fahrzeuge

- `AmphibiousEnter=` / `AmphibiousUnload=` (Typwert, Fallback `[General]`,
  Standard `false`) erlauben Ein-/Aussteigen auf Wasser. Mit `AmphibiousUnload`
  prüft das Entladen die Bodenkosten der Transportzelle für den `SpeedType` des
  ersten Passagiers; kann dieser die aktuelle Zelle nicht durchqueren, sucht das
  Fahrzeug mit dessen `SpeedType` und `MovementZone` eine passierbare Zelle, und
  jeder weitere Passagier wird erneut geprüft. Eine erfolglose Ufersuche nimmt
  den Kann-nicht-entladen-Ausgang, statt eine leere Zelle zuzuweisen.
- `Ammo.AutoDeployMinimumAmount=`, `Ammo.AutoDeployMaximumAmount=`,
  `Ammo.DeployUnlockMinimumAmount=`, `Ammo.DeployUnlockMaximumAmount=`
  (Standard `-1`, deaktiviert) begrenzen automatisches Entfalten und die
  Entfaltungszulassung nach Munition. Die Fahrzeug-KI stellt `Unload` danach
  ein bzw. ab; beim Abbruch der Landung eines luftgebundenen einfachen
  Deployers wird der Jumpjet wieder auf `Ascending` gesetzt.
- `Ammo.AddOnDeploy=` bleibt die bestehende Munitionsänderung beim Entfalten.
- `Image.ConditionYellow=` / `Image.ConditionRed=` sowie
  `WaterImage.ConditionYellow=` / `WaterImage.ConditionRed=` benennen die
  Typen für beschädigte bzw. Wasser-beschädigte Bilder. Nur registrierte
  Vehicle-Typen werden angenommen, und der Wechsel setzt voraus, dass der lokale
  Spieler die echte Einheit klar sieht; hat ein SHP-Ziel kein geladenes Bild,
  bleibt das vorherige Bild erhalten.
- `JumpjetTilt=` und `JumpjetTilt.ForwardAccelFactor=`,
  `JumpjetTilt.ForwardSpeedFactor=`, `JumpjetTilt.SidewaysRotationFactor=`,
  `JumpjetTilt.SidewaysSpeedFactor=` fallen auf `[AudioVisual]` zurück
  (Standard deaktiviert, Faktoren `1.0`). Aktiviert addiert ein lebendes,
  fliegendes Jumpjet-VXL, das nicht von einem anderen Bewegungsmodul gehalten
  wird (z. B. Magnetron oder Zeitverzerrung) und dessen native Neigungswinkel
  unter `0.005` liegen, Vorwärtsneigung aus Geschwindigkeit und Beschleunigung
  sowie Seitennneigung aus der Drehdifferenz; die kombinierten Winkel werden
  auf sieben-Bit-`DirStruct`-Richtungen quantisiert und als X- dann
  Y-Drehung angewandt. Ab dem Schwellwert gilt die native Neigungsmatrix. Der
  Schatten folgt dem Schattenzweig in Phobos' `Hooks.MatrixOp.cpp` und nutzt
  die rohen, nicht quantisierten Winkel: Erst wenn mindestens ein Winkel
  absolut `0.005` erreicht, wird die Schattenmatrix um X und dann Y gedreht und
  die Schattenmaske samt Rumpfmaske und HD-Abdeckung fuer diesen Winkel neu
  aufgebaut. Darunter bleibt der ungekippte statische Schatten erhalten.
- `TurretResponse=` steuert die Rückstellung des Turms zum Rumpf ohne Ziel.
  Ungesetzt gilt Phobos' `FootExt::CannotMove`: `Speed=0`, ein getöteter Fahrer
  oder eine `MovementRestrictedTo`-Abweichung verhindert die Rückstellung,
  während ein `LocomotorSource`-Lift und eine `Tunnel`-Zelle ohne Jumpjet die
  Rückstellung erlauben und eine Brücke über Water/Beach wie `Road` verglichen
  wird; `true` überschreibt dies, `false` verhindert die Rückstellung.
- `FireUp=` / `FireUp.ResetInRetarget=` (ART, Standard `-1`, `true`) steuern
  die Feuerschussanimation turmloser SHP-Fahrzeuge: Der native Feuerschuss-
  Zähler läuft vor dem Schuss und wartet auf die `FireUp`-Bildnummer. Eine
  Einheit ohne `OpportunityFire` bricht die Animation beim Fahren ab. Bei einem
  nichtleeren Ziel setzt `FireUp.ResetInRetarget` den Zähler zurück, ebenso ein
  Ziel außerhalb der Reichweite der gewählten Waffe; ein leeres Ziel allein
  setzt ihn nicht zurück. Die Rücksetzung gilt für alle turmlosen Einheiten und
  verlangt kein `FireUp=`.
- `Deploy.SkipPassengerUnload=`, `Deploy.NoPassenger=`,
  `Deploy.NoTiberium=` erlauben Deploy-Fahrzeugen mit Passagieren, den
  Passagier-Ausstieg zu überspringen; `Deploy.NoTiberium=` verhindert das
  Entfalten eines Erzfahrzeugs mit Fracht: `Mission_Unload` hält ein
  Erzfahrzeug/Weeder mit Funkkontakt, laufendem Entladen oder Fracht bei
  gesetztem Schluessel im Erzfahrzeug-Zweig statt im Deploy- oder
  Passagierzweig; leer faehrt es weiterhin aus.
- `HoverDrownable=` (Typwert, Fallback `[General]`, Standard `true`) bestimmt,
  ob ein lahmgelegtes Hover-Fahrzeug auf Wasser sinkt.
- `DefaultMirageDisguises=` ersetzt die Tarnungsliste dieses Fahrzeugs. Unbekannte Geländenamen werden vor der Scenario-Ziehung verworfen; enthält die Liste kein gültiges Gelände, bleibt die Einheit ungetarnt und es wird kein RNG gezogen.
- `ExtraTurretCount=`, `ExtraTurretOffsetN=`, `BurstPerTurret=` steuern die
  Mehrfachturm-Schussgeometrie und -darstellung. Jeder zusaetzliche Turm- und
  Laufplatz hat eine eigene Rueckstosskomponente (`Ext/Unit/Body.cpp:423-460`):
  Jeder Schuss waehlt den Turm ueber `BurstPerTurret` und den Lauf ueber den
  Burst-Index modulo `(ExtraBarrelCount+1)*(ExtraTurretCount+1)` und setzt die
  gewaehlte native oder zusaetzliche Komponente zuerst auf null zurueck und
  startet sie dann. Zusaetzlicher Rueckstoss ist reine Darstellung und liegt
  nicht in den Speicherdaten; ein Spielstand mitten im Rueckstoss setzt die
  zusaetzlichen Komponenten ruhend fort. Der Standard-VXL-Pfad zeichnet die
  Turmkopien an ihren Offsets (Standard `(0,0,0)`), sortiert nach Hoehe,
  projizierter Y- und X-Bildschirmposition; Laeufe werden mit
  `BarrelOffset`/`ExtraBarrelOffsetN` seitlich versetzt, folgen der
  `BarrelOverTurret`-Reihenfolge und erben den Rueckstoss ihres Turms sowie
  ihren eigenen Laufrueckstoss. `Model=`-GLB-Einheiten zeichnen dieselben Kopien
  ueber `ModelUnitCopy` mit Gruppenoffsets, Rueckstoss und Laufreihenfolge;
  dieselben Kopien werden in die Modell-Schattenmaske abgeflacht, sodass jeder
  zusaetzliche Turm und Lauf zusammen mit dem Basisteil einen Schatten wirft.
  HD-Voxelbilder wiederholen das kombinierte Turm-/Laufbild an jedem
  zusaetzlichen Turm-Offset, sodass `ExtraTurretCount=` und `BurstPerTurret=`
  ihr HD-Aussehen behalten. Liefert das Paket zusaetzlich getrennte Turm- und
  Laufbilder, zeichnen sich `ExtraBarrelCount=`, `BarrelOffset=` und
  `BarrelOverTurret=` mit Anordnung, Reihenfolge und eigenem Rueckstoss auch
  in HD wie im VXL-Pfad; mit nur dem kombinierten Bild fallen diese
  Lauf-Schluessel auf den VXL- oder `Model=`-Pfad zurueck.

## Waffen

- Waffenschluessel `Burst.Delays=` und `Burst.FireWithinSequence=` (nur
  Phobos): `Burst.Delays` gibt den Burst-Abstand je Schuss an (Schuss 0 ohne
  Verzoegerung, ueber die Liste hinaus gilt der letzte Eintrag, fehlende
  Eintraege nutzen die nativen zufaelligen 3..5 Bilder, Indizes ueber 0
  mindestens ein Bild). `Burst.FireWithinSequence` verschiebt das
  `FireUp`-Schussbild turmloser SHP-Fahrzeuge um die kumulierte Burst-Verzoegerung;
  liegt der projizierte naechste Schuss ausserhalb der Feuerschussanimation,
  folgt ein volles Nachladen mit zurueckgesetztem Burst-Index.
- Die separate `<Image>tur.shp`-Turmdatei fuer `Turret=yes`-SHP-Fahrzeuge wird
  mit bis zu 64 Bildern in den Sprite-Atlas geladen: 32 Richtungsbilder auf
  0..31 und, wenn vorhanden, 32 passende Schattenbilder auf 32..63. Der
  Turmschatten wird nur aus einer 64-Bild-Datei gezeichnet; bei 32 Bildern
  bleibt der Schatten beim Rumpf und Turmrahmen werden nie als Schatten
  behandelt. Fehlt die Datei, bleibt der eingebettete Turmblock aktiv.
