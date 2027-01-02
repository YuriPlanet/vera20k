# Beförderungsanimationen und beförderte Spawns (`Promote.*`)

Phobos erlaubt einem Typ, pro Stufe die bei einer Beförderung abgespielte
Animation zu nennen und damit die globalen `[AudioVisual]`-Listen zu
überschreiben; ein `Spawns=`-Träger hebt außerdem seine Kinder auf seinen
eigenen Veteranenrang.

```ini
[General]
Promote.IncludeSpawns=false             ; Valueable<bool>

[AudioVisual]
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>

[SOMETECHNO]
Promote.IncludeSpawns=                  ; Nullable<bool>, fällt auf [General] zurück
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>
```

## Native Belege und Hooks

| Adresse | Hook | Verhalten |
| --- | --- | --- |
| `0x6FA07A` | `TechnoClass_AI_PromoteAnim` | Ersetzt den `GetRemainingLevel`-Aufruf im Beförderungsblock und setzt bei `0x6FA07F` fort, läuft also bei jeder erkannten Rangänderung — vor den nativen Sound- und Elite-Blitz-Zweigen (`Ext/Techno/Hooks.cpp:158-170`). |
| `0x6B7282` | `SpawnManagerClass_AI_PromoteSpawns` | Nach dem Neustart des Update-Timers und vor dem Slot-Durchlauf: wenn `Promote.IncludeSpawns.Get([General])` des Trägertyps zutrifft, erhält jedes Slot-Kind unter dem Veteranenrang des Trägers `Veterancy.Add(owner - child)` (`Ext/Techno/Hooks.Misc.cpp:216-238`). |

`TechnoExt::ShowPromoteAnim` (`Ext/Techno/Body.Visuals.cpp:863-874`) wählt die
Liste der Stufe — die eigene Typenliste, wenn sie nicht leer ist, sonst die
`[AudioVisual]`-Liste dieser Stufe — und spielt einen
`AnimExt::CreateRandomAnim`-Eintrag aus den Namen, die auf einen deklarierten
Animationstyp (die `[Animations]`-Liste) auflösen, mit dem Objekt als
Owner-Object und dessen Haus als Owner.

Die `GetRemainingLevel`-Codes sind `0` Elite, `1` Veteran, `2` Rookie. Der Hook
prüft nur `== Veteran`; sein `else if` löst daher die **Elite**-Liste für jede
andere Stufe aus, einschließlich einer Rückstufung auf Rookie. Der Hook läuft,
wann immer der erkannte Rang vom Cache abweicht und der Cache bereits erkannt
wurde — nicht bei der ersten Erkennung nach der Erstellung und nicht bei
unverändertem Rang.

`Veterancy.Add(owner - child)` berechnet Differenz und Addition unter gamemds
53-Bit-x87-Wort, begrenzt die Summe auf `[General] VeteranCap` und speichert
das verengte `f32`. Der Rang-Cache des Kindes bleibt unberührt, sodass der
nächste `TechnoClass::AI`-Besuch die Überschreitung über den normalen
Sound/Blitz-Pfad meldet.

## Zuständigkeit in VERA20K

- `rules::phobos_promote::PhobosPromoteGlobals` hält `[General]
  Promote.IncludeSpawns` und die beiden `[AudioVisual]`-Listen;
  `RuleSet::phobos_promote_globals` trägt sie. `ObjectType` hält die drei
  Typfelder `phobos_promote_include_spawns`,
  `phobos_promote_veteran_animation` und `phobos_promote_elite_animation`.
- `sim::world::techno_ai::common_body::veterancy_promotion_step` ist der
  Besitzer des Rangwechsels; `show_promote_anim` löst Typ-/Globalstufe auf,
  wählt mit `anim_class::pick_random_anim_type` einen aufgelösten Namen und
  erzeugt die Animation über `Simulation::spawn_owned_anim` bei
  `object_get_coords`.
- `sim::spawn_manager_state::ai` ruft `SpawnHost::promote_spawned_ranks` nach
  dem Neustart des Update-Timers; `WorldSpawn` implementiert es über die
  Manager-Slots und `Veterancy::promote_toward`.
- Der Digest-Teil `phobos-promote-v1` nennt alle drei Schlüssel und faltet
  globale und typbezogene Werte, wenn Phobos aktiv ist und ein Wert vom
  Standard abweicht.
- Tests liegen in `sim::world::techno_ai::promotion_sound_tests` und
  `sim::spawn_manager_tests`.

## Beibehaltene Phobos-Eigenheiten

- Die Typ-Animationlisten ersetzen die globalen Listen je Stufe; ein leerer
  oder fehlender Typschlüssel behält die globale Liste der Stufe.
- Die Veteranenliste läuft nur bei `Rank::Veteran`; die Eliteliste ist der
  `else`-Zweig auch für einen Rookie-Wechsel und für einen Veteranenwechsel
  mit leerer Veteranenliste. `Promote.EliteAnimation` fällt im Quellcode nicht
  auf `Promote.VeteranAnimation` zurück.
- `Promote.IncludeSpawns` ist am Typ `Nullable` und global ein `Valueable`
  ohne Unset-Zustand; ein Typ-`no` überschreibt ein globales `yes`.
- Das Anheben der Spawns läuft im KI-Takt des Managers (nach dessen Gate),
  nicht jeden Frame, und betrifft jeden Slot mit Einheit unabhängig vom
  Slot-Zustand.

## Restunterschiede

- **`GetCenterCoords`-Mittelhöhe.** Die Animation wird bei `GetCoords`
  (`object_get_coords`) statt am nativen Mittelhöhenpunkt erzeugt. Auslöser:
  jede Beförderungsanimation; Wirkung: kleine Z-Abweichung; rein visuell.
- **Ares-Build.** Der hier dokumentierte Phobos-Hook ist der Nicht-Ares-Zweig;
  Ares übernimmt den Beförderungsschritt (`Simulation::update_ares_veterancy`),
  daher führt ein Spiel mit aktivem Ares diesen Animations-Hook nicht aus.
  Auslöser: Ares-Spiele mit gesetzten Schlüsseln; Wirkung: keine
  Beförderungsanimation; rein visuell.
