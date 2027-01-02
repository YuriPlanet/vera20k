# Promotion animations and promoted spawns (`Promote.*`)

Phobos lets a type name the animation that plays when it is promoted, per
tier, overriding the global `[AudioVisual]` lists; and lets a `Spawns=` parent
lift its children to its own Veterancy.

```ini
[General]
Promote.IncludeSpawns=false             ; Valueable<bool>

[AudioVisual]
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>

[SOMETECHNO]
Promote.IncludeSpawns=                  ; Nullable<bool>, falls back to [General]
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>
```

## Native evidence and hooks

| Address | Hook | Behavior |
| --- | --- | --- |
| `0x6FA07A` | `TechnoClass_AI_PromoteAnim` | Replaces the promotion block's `GetRemainingLevel` call and resumes at `0x6FA07F`, so it runs on every sampled rank change — before the stock sound and elite-flash arms (`Ext/Techno/Hooks.cpp:158-170`). |
| `0x6B7282` | `SpawnManagerClass_AI_PromoteSpawns` | After the update-timer restart and before the slot walk: with the owner type's `Promote.IncludeSpawns.Get([General])`, every slot child below the owner's Veterancy takes `Veterancy.Add(owner - child)` (`Ext/Techno/Hooks.Misc.cpp:216-238`). |

`TechnoExt::ShowPromoteAnim` (`Ext/Techno/Body.Visuals.cpp:863-874`) picks the
tier's list — the type's own list when non-empty, otherwise that tier's
`[AudioVisual]` list — and plays one `AnimExt::CreateRandomAnim` entry over
the names that resolve to a declared animation type (`[Animations]` list), with
the object as owner-object and its house as owner.

The `GetRemainingLevel` codes are `0` Elite, `1` Veteran, `2` Rookie. The hook
tests only `== Veteran`; its `else if` therefore fires the **elite** list for
every other tier, including a demotion back to Rookie. The hook runs whenever
the sampled rank differs from the cache and the cache was already sampled —
not on the first sample after construction, and not while the rank is
unchanged.

`Veterancy.Add(owner - child)` runs the difference and the addition under
gamemd's ambient 53-bit x87 word, caps the sum at `[General] VeteranCap`, and
stores the narrowed `f32`. The child's rank cache is untouched, so the next
`TechnoClass::AI` visit announces the crossing through the ordinary
sound/flash path.

## Where VERA20K owns it

- `rules::phobos_promote::PhobosPromoteGlobals` holds `[General]
  Promote.IncludeSpawns` and the two `[AudioVisual]` lists;
  `RuleSet::phobos_promote_globals` carries them. `ObjectType` holds the three
  per-type fields `phobos_promote_include_spawns`,
  `phobos_promote_veteran_animation` and `phobos_promote_elite_animation`.
- `sim::world::techno_ai::common_body::veterancy_promotion_step` is the
  rank-crossing owner; `show_promote_anim` resolves the type/global tier,
  picks a resolved name with `anim_class::pick_random_anim_type`, and spawns
  through `Simulation::spawn_owned_anim` at `object_get_coords`.
- `sim::spawn_manager_state::ai` calls `SpawnHost::promote_spawned_ranks`
  after the update-timer restart; `WorldSpawn` implements it over the
  manager's slots and `Veterancy::promote_toward`.
- Digest part `phobos-promote-v1` names all three keys and folds the global
  and per-type values when Phobos plays and a value differs from its default.
- Tests live in `sim::world::techno_ai::promotion_sound_tests` and
  `sim::spawn_manager_tests`.

## Phobos quirks kept

- The type animation lists replace the global lists per tier; an empty or
  absent type key keeps the global list of that tier.
- The veteran list plays only at `Rank::Veteran`; the elite list is the
  `else` arm for a Rookie crossing too, and for a Veteran crossing whose
  veteran list is empty. `Promote.EliteAnimation` has no fallback to
  `Promote.VeteranAnimation` in the source.
- `Promote.IncludeSpawns` is `Nullable` on the type and a `Valueable` global
  with no unset state; a type `no` overrides a global `yes`.
- The spawn lift runs on the manager's AI cadence (after its gate), not every
  frame, and applies to every slot that holds a unit regardless of its state.

## Residuals

- **`GetCenterCoords` centre height.** The anim is placed at `GetCoords`
  (`object_get_coords`) instead of the native centre-height point. Trigger:
  any promote animation. Impact: a small Z offset; visual-only.
- **Ares build.** The Phobos hook documented here is the non-Ares arm; Ares
  owns the promotion step (`Simulation::update_ares_veterancy`), so a game
  with Ares active does not take this animation hook. Trigger: Ares games with
  the keys set. Impact: no promote animation; visual-only.
