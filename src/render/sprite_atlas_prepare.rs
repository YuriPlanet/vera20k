//! Collect the SHP frames, palettes and picture sources for an atlas build or refresh.

use super::*;
use crate::render::picture_atlas::PictureSources;

/// The decoded game-pixel frames of the picture files drawn together, at
/// most, on Android: a file group's decoded frames are held while its sprites
/// are drawn, then released. Each is 5 bytes a canvas pixel and the cache
/// holds a whole map's worth otherwise (docs/en/android.md, "Memory at match
/// start"). Elsewhere every file is one group.
#[cfg(target_os = "android")]
const PICTURE_DECODE_CHUNK_BYTES: u64 = 192 << 20;
#[cfg(target_os = "horizon")]
const PICTURE_DECODE_CHUNK_BYTES: u64 = 128 << 20;
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const PICTURE_DECODE_CHUNK_BYTES: u64 = u64::MAX;

/// Split files whose decoded frames take `bytes` each into consecutive groups
/// of at most `budget` bytes (a file larger than the budget is a group of its
/// own), as ranges of file indices.
fn picture_decode_chunks(bytes: &[u64], budget: u64) -> Vec<std::ops::Range<usize>> {
    let mut chunks = Vec::new();
    let (mut start, mut total) = (0, 0u64);
    for (index, &size) in bytes.iter().enumerate() {
        if index > start && total.saturating_add(size) > budget {
            chunks.push(start..index);
            (start, total) = (index, 0);
        }
        total = total.saturating_add(size);
    }
    if start < bytes.len() {
        chunks.push(start..bytes.len());
    }
    chunks
}

#[cfg(all(test, tests_render_s_z))]
mod chunk_tests {
    use super::picture_decode_chunks;

    #[test]
    fn files_group_up_to_the_budget_and_never_split() {
        assert_eq!(
            picture_decode_chunks(&[], 10),
            Vec::<std::ops::Range<usize>>::new()
        );
        assert_eq!(picture_decode_chunks(&[4, 4, 4], u64::MAX), [0..3]);
        assert_eq!(
            picture_decode_chunks(&[4, 4, 4, 4, 4], 10),
            [0..2, 2..4, 4..5]
        );
        assert_eq!(picture_decode_chunks(&[30, 4, 40], 10), [0..1, 1..2, 2..3]);
    }
}

pub fn prepare_sprite_atlas(
    max_texture_dimension_2d: u32,
    entities: &crate::sim::entity_store::EntityStore,
    has_miners: bool,
    asset_manager: &AssetManager,
    palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    rules: Option<&RuleSet>,
    art: Option<&ArtRegistry>,
    house_colors: &HouseColorMap,
    extra_building_types: &[&str],
    anim_remap_keys: &HashSet<AnimRemapKey>,
    cell_drawer_type_ids: &HashSet<String>,
    additional_keys: &HashSet<ShpSpriteKey>,
    cell_palette: Option<&Palette>,
    existing: Option<&SpriteAtlas>,
    interner: Option<&crate::sim::intern::StringInterner>,
    static_animations: Option<&HashSet<String>>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    anim_demand: &crate::render::sprite_atlas_demand::AnimDemand,
) -> PreparedSpriteAtlas {
    let started = Instant::now();
    let previous_atlas = existing;
    let phobos = rules.is_some_and(|rules| rules.phobos());

    // Step 1: object keys, for the (type, house colour) pairs the atlas has
    // not collected — every pair at map load. Structures get facing 0 since
    // buildings don't rotate.
    let collected = |type_id: &str, color| {
        previous_atlas.is_some_and(|atlas| atlas.covers_object(type_id, color))
    };
    let drop_pod_images = drop_pod_object_pairs(entities, house_colors, rules, interner);
    let new_objects: HashSet<(String, HouseColorIndex)> =
        object_pairs(entities, house_colors, extra_building_types, interner)
            .chain(
                drop_pod_images
                    .iter()
                    .map(|(type_id, color)| (type_id.as_str(), *color)),
            )
            .filter(|&(type_id, color)| !collected(type_id, color))
            .map(|(type_id, color)| (type_id.to_string(), color))
            .collect();
    let new_remaps: HashSet<AnimRemapKey> = anim_remap_keys
        .iter()
        .filter(|remap| {
            !previous_atlas.is_some_and(|atlas| atlas.covered_anim_remaps.contains(*remap))
        })
        .cloned()
        .collect();
    let mut needed: HashSet<ShpSpriteKey> = HashSet::new();
    // VERA-only, experimental (docs/en/picture-model-art.md): None unless some
    // art section declares Picture=.
    let mut picture_routes = PictureRoutes::new(art, rules, asset_manager, theater_name);
    let browser_pictures = cfg!(all(
        feature = "wasm",
        target_arch = "wasm32",
        target_os = "unknown"
    ));
    let mut pictures = PictureSources::default();
    let mut object_sources = insert_new_object_keys(
        &mut needed,
        &new_objects,
        &drop_pod_images,
        entities,
        interner,
        asset_manager,
        theater_ext,
        theater_name,
        rules,
        art,
        picture_routes.as_mut(),
    );

    // Frame counts and source files registered so far: a refresh extends the
    // atlas's own and replaces them only once it has succeeded.
    let (mut active_anim_frame_counts, mut make_frame_counts, mut shp_files) = previous_atlas
        .map(|atlas| {
            (
                atlas.active_anim_frame_counts.clone(),
                atlas.make_frame_counts.clone(),
                atlas.shp_files.clone(),
            )
        })
        .unwrap_or_default();
    let mut object_shp_frame_counts = previous_atlas
        .map(|atlas| atlas.object_shp_frame_counts.clone())
        .unwrap_or_default();
    for ((kind, type_id), source) in &object_sources {
        if let Some(source) = source
            && let Ok(frame_count) = u16::try_from(source.shp.frames.len())
        {
            let key = type_id.to_ascii_uppercase();
            object_shp_frame_counts.insert(key.clone(), frame_count);
            shp_files.insert((*kind, key), source.found_name.clone());
        }
    }
    // VERA-only, experimental (docs/en/picture-model-art.md): a picture object's
    // physical frame count is its picture's.
    if let Some(routes) = picture_routes.as_mut() {
        for (type_id, _) in &new_objects {
            if let Some(Some(count)) = routes.object_frames(type_id) {
                object_shp_frame_counts.insert(type_id.to_ascii_uppercase(), count);
            }
        }
    }
    // Frozen DrawAll4D1890 uses a saved body frame and the physical image's
    // second half as its shadow, even when the live Building no longer exists.
    // Reuse the decoded-source owner for both registration and rendering.
    needed.extend(additional_keys.iter().cloned());
    for key in additional_keys {
        // VERA-only, experimental (docs/en/picture-model-art.md): a picture key
        // counts its picture's frames; its SHP is never opened.
        if let Some(routes) = picture_routes.as_mut()
            && let Some(source) = routes.key(key)
        {
            if key.palette_context.image_kind() == ShpImageKind::Object
                && let Some(count) = routes.frame_count(&source)
            {
                object_shp_frame_counts.insert(key.type_id.to_ascii_uppercase(), count);
                if rules
                    .and_then(|rules| rules.object(&key.type_id))
                    .is_some_and(|object| {
                        object.category == crate::rules::object_type::ObjectCategory::Building
                    })
                    && let Some(shadow) = fogged_shadow_key(key, count)
                {
                    needed.insert(shadow);
                }
            }
            continue;
        }
        let source = object_sources
            .entry((key.palette_context.image_kind(), key.type_id.to_string()))
            .or_insert_with(|| {
                load_shp_source(
                    asset_manager,
                    &key.type_id,
                    None,
                    theater_ext,
                    theater_name,
                    rules,
                    art,
                    key.palette_context.image_kind(),
                )
            });
        let Some(source) = source else { continue };
        let Ok(count) = u16::try_from(source.shp.frames.len()) else {
            continue;
        };
        if key.palette_context.image_kind() == ShpImageKind::Object {
            object_shp_frame_counts.insert(key.type_id.to_ascii_uppercase(), count);
        }
        shp_files.insert(
            (
                key.palette_context.image_kind(),
                key.type_id.to_ascii_uppercase(),
            ),
            source.found_name.clone(),
        );
        if key.palette_context.image_kind() == ShpImageKind::Object
            && rules
                .and_then(|rules| rules.object(&key.type_id))
                .is_some_and(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                })
            && let Some(shadow) = fogged_shadow_key(key, count)
        {
            needed.insert(shadow);
        }
    }
    let mut projectile_files = previous_atlas
        .map(|atlas| atlas.projectile_files.clone())
        .unwrap_or_default();
    register_projectile_frames(
        &mut needed,
        &mut projectile_files,
        asset_manager,
        rules,
        house_colors,
        theater_ext,
        theater_name,
        picture_routes.as_mut(),
    );

    // Step 1b: Collect every declared building animation frame required by art
    // metadata. Runtime owns timing; atlas construction only ensures that a
    // live `BuildingAnimOverlays` frame is drawable.
    //
    // The keys follow this build's own count, never the atlas's: a name that
    // is also a world effect (e.g. GAPOWR_A) holds the effect count there,
    // shadow half included. Map load counts building animations before the
    // effects, so a building on the map at load gets the same frames as one
    // that appears later, and the effect keeps the presentation count.
    let mut building_anim_counts: HashMap<String, (u16, u16)> = HashMap::new();
    if let Some(art_reg) = art {
        let mut registered_slots = HashSet::new();
        for (type_id, house_color) in &new_objects {
            let rules_image: String = rules
                .and_then(|r| r.object(type_id))
                .map(|o| o.image.clone())
                .unwrap_or_else(|| type_id.clone());
            let Some(entry) = art_reg.resolve_metadata_entry(type_id, &rules_image) else {
                continue;
            };
            // Slot 9's row is rules-owned (`0x00464450`), so no art row
            // names a turret animation.
            let turret = rules
                .and_then(|rules| rules.object(type_id))
                .and_then(art_data::shp_turret_anim_config);
            for anim in entry.building_anims.iter().chain(turret.iter()) {
                // Original location: `RA2-GAME.EXE-IDB` canon,
                // `assets.unitShpFrameSelection.ra2yr.json` and
                // `assets.buildingDrawOffsets.ra2yr.json`: declared
                // Idle/Super/Special frames are chosen by the live object
                // animation state, not collapsed to atlas frame zero.
                let variants = [&anim.damaged_variant, &anim.garrisoned_variant];
                let anims = std::iter::once((anim.anim_type.as_str(), anim.loop_end)).chain(
                    variants
                        .into_iter()
                        .flatten()
                        .map(|variant| (variant.anim_type.as_str(), variant.loop_end)),
                );
                // A turret row shows any entry of the 32-frame table
                // `0x007F4890`, whatever its animation's own LoopEnd.
                let facing_frames = if anim.native_slot == 9 {
                    crate::util::direction_tables::DRAGON_FRAME_TABLE.len() as u16
                } else {
                    0
                };
                for root in anims {
                    // Next changes the animation in place. Each successor
                    // keeps the slot and chooses its own palette. Visit each
                    // type once per owner colour, including in cyclic chains.
                    let mut current = Some(root);
                    while let Some((anim_type, loop_end)) = current {
                        if !registered_slots
                            .insert((anim_type.to_ascii_uppercase_smolstr(), *house_color))
                        {
                            break;
                        }
                        register_building_anim(
                            &mut needed,
                            &mut building_anim_counts,
                            &mut shp_files,
                            asset_manager,
                            art_reg,
                            rules,
                            anim_type,
                            loop_end.max(facing_frames),
                            *house_color,
                            house_colors,
                            theater_ext,
                            theater_name,
                            phobos,
                            picture_routes.as_mut(),
                        );
                        current = art_reg
                            .anim_runtime_config(anim_type)
                            .and_then(|config| config.next.as_deref())
                            .and_then(|next| {
                                let config = art_reg.anim_runtime_config(next)?;
                                Some((next, u16::try_from(config.loop_end).unwrap_or_default()))
                            });
                    }
                }
            }
            // BibShape: ground-level pad SHP (e.g., refinery dock GAREFNBB).
            // The bib supplies the pixels. The building owns their palette.
            let Some(bib) = &entry.bib_shape else {
                continue;
            };
            let palette_context = building_art_palette_context(entry, rules, type_id);
            // VERA-only, experimental (docs/en/picture-model-art.md): a bib named
            // beside a declared Picture= counts its picture's frames; its SHP
            // is never opened.
            if let Some(routes) = picture_routes.as_mut()
                && let Some(source) = routes.bibs.get(&bib.to_ascii_uppercase()).cloned()
            {
                let name = bib.to_ascii_uppercase();
                let count = match object_shp_frame_counts.get(&name) {
                    Some(&count) => Some(count),
                    None => routes.frame_count(&source),
                };
                if let Some(count) = count {
                    object_shp_frame_counts.insert(name.clone(), count);
                    for frame in 0..count {
                        needed.insert(ShpSpriteKey {
                            palette_context,
                            type_id: name.as_str().into(),
                            facing: 0,
                            frame,
                            house_color: *house_color,
                        });
                    }
                }
            } else {
                let name = bib.to_ascii_uppercase();
                let source = object_sources
                    .entry((ShpImageKind::Object, name.clone()))
                    .or_insert_with(|| {
                        load_shp_source(
                            asset_manager,
                            &name,
                            None,
                            theater_ext,
                            theater_name,
                            rules,
                            art,
                            ShpImageKind::Object,
                        )
                    });
                if let Some(source) = source {
                    let Ok(count) = u16::try_from(source.shp.frames.len()) else {
                        continue;
                    };
                    shp_files.insert(
                        (ShpImageKind::Object, name.clone()),
                        source.found_name.clone(),
                    );
                    object_shp_frame_counts.insert(name.clone(), count);
                    for frame in 0..count {
                        needed.insert(ShpSpriteKey {
                            palette_context,
                            type_id: name.as_str().into(),
                            facing: 0,
                            frame,
                            house_color: *house_color,
                        });
                    }
                }
            }
        }
    }
    for (anim_type, (count, _)) in building_anim_counts {
        active_anim_frame_counts.entry(anim_type).or_insert(count);
    }

    // Step 1c: every frame of each registered building's make (build-up) SHP,
    // a separate file (e.g., GTCNSTMK.SHP) showing the building assembling.
    if let Some(art_reg) = art {
        collect_building_make_asset_requests(
            &mut needed,
            &mut make_frame_counts,
            &mut object_shp_frame_counts,
            &mut shp_files,
            &new_objects,
            asset_manager,
            rules,
            art_reg,
            theater_name,
            picture_routes.as_mut(),
        );
    }

    let mut building_type_bounds = previous_atlas
        .map(|atlas| atlas.building_type_bounds.clone())
        .unwrap_or_default();
    // VERA-only, experimental (docs/en/picture-model-art.md): the body, Buildup
    // and bib pictures the bounds below fold, decoded side by side.
    // Horizon also needs a bounded first pass. Avoid retaining the entire
    // set of decoded building pictures before chunked atlas construction.
    let bounded_bounds = browser_pictures || cfg!(target_os = "horizon");
    if !bounded_bounds && let Some(routes) = picture_routes.as_ref() {
        let sources: Vec<PictureSource> = new_objects
            .iter()
            .filter(|(type_id, _)| !building_type_bounds.contains_key(type_id))
            .filter_map(|(type_id, _)| {
                let body = routes.object(type_id)?;
                let bib = routes
                    .art
                    .get(&body.section)
                    .and_then(|entry| entry.bib_shape.as_deref())
                    .and_then(|bib| routes.bibs.get(&bib.to_ascii_uppercase()))
                    .cloned();
                Some([Some(body), routes.buildup(type_id), bib])
            })
            .flatten()
            .flatten()
            .collect();
        pictures.prefetch(&sources, routes.art, asset_manager, theater_name);
    }
    for (type_id, _) in &new_objects {
        if building_type_bounds.contains_key(type_id) {
            continue;
        }
        let Some(object) = rules
            .and_then(|rules| rules.object(type_id))
            .filter(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            })
        else {
            continue;
        };
        // VERA-only, experimental (docs/en/picture-model-art.md): the same union
        // over the body, Buildup and bib pictures' drawn frame rectangles.
        if let Some(routes) = picture_routes.as_ref()
            && let Some(body) = routes.object(type_id)
        {
            let buildup = routes.buildup(type_id);
            let bib = routes
                .art
                .get(&body.section)
                .and_then(|entry| entry.bib_shape.as_deref())
                .and_then(|bib| routes.bibs.get(&bib.to_ascii_uppercase()));
            // Keep only this building's bounds inputs. The atlas
            // decodes the compressed files later in bounded batches.
            if bounded_bounds {
                pictures = PictureSources::default();
            }
            let bounds = pictures.building_bounds(
                routes.art,
                asset_manager,
                theater_name,
                &body,
                buildup.as_ref(),
                bib,
            );
            building_type_bounds.insert(type_id.clone(), bounds);
            continue;
        }
        // Reuse the body/bib bindings already chosen above and the registered
        // make filename; do not resolve another candidate or decode pixels.
        let Some(main) = object_sources.get(&(ShpImageKind::Object, type_id.clone())) else {
            continue;
        };
        let make_file = shp_files.get(&(
            ShpImageKind::Object,
            format!("{type_id}_MAKE").to_ascii_uppercase(),
        ));
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let make = make_file.and_then(|file| asset_manager.get_ref(file));
        // The browser build's: the make SHP read for its bounds alone, not
        // kept by its archive in wasm memory, which never shrinks.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let make_share = make_file.and_then(|file| asset_manager.get_shared(file));
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let make = make_share.as_deref();
        if make_file.is_some() && make.is_none() {
            continue;
        }
        let bib = art
            .and_then(|art| art.resolve_metadata_entry(type_id, &object.image))
            .and_then(|entry| entry.bib_shape.as_ref())
            .and_then(|bib| object_sources.get(&(ShpImageKind::Object, bib.to_ascii_uppercase())))
            .and_then(Option::as_ref);
        match building_type_render_bounds(
            main.as_ref().map(|source| source.data.as_ref()),
            make,
            bib.map(|source| source.data.as_ref()),
        ) {
            Ok(bounds) => {
                building_type_bounds.insert(type_id.clone(), bounds);
            }
            Err(error) => log::warn!("Building bounds unavailable for {type_id}: {error}"),
        }
    }

    // Step 1c': a war factory's unload art (`ArtEntry::factory_door`), every
    // frame of each SHP, shadows included. `BuildingClass::DrawIt @
    // 0x0043D290` draws it through the building's own DrawSHP, like the bib.
    if let Some(art_reg) = art {
        for (type_id, color) in &new_objects {
            let rules_image: String = rules
                .and_then(|r| r.object(type_id))
                .map(|o| o.image.clone())
                .unwrap_or_else(|| type_id.clone());
            let Some(entry) = art_reg.resolve_metadata_entry(type_id, &rules_image) else {
                continue;
            };
            let palette_context = building_art_palette_context(entry, rules, type_id);
            for name in entry.factory_door.names() {
                let upper = name.to_ascii_uppercase();
                // VERA-only, experimental (docs/en/picture-model-art.md): a door
                // named beside a declared Picture= counts its picture's
                // frames; its SHP is never opened.
                let picture = picture_routes.as_mut().and_then(|routes| {
                    let source = routes.doors.get(&upper)?.clone();
                    Some(routes.frame_count(&source))
                });
                let count = match (object_shp_frame_counts.get(&upper), picture) {
                    (Some(&count), _) => count,
                    (None, Some(None)) => continue,
                    (None, Some(Some(count))) => {
                        object_shp_frame_counts.insert(upper.clone(), count);
                        count
                    }
                    (None, None) => {
                        let candidates = art_data::theater_shp_names(&upper, theater_name)
                            .map(|name| format!("{name}.SHP"));
                        let Some((file, data)) = find_shp(asset_manager, &candidates) else {
                            continue;
                        };
                        let Ok(count) = ShpFile::frame_count_from_bytes(&data) else {
                            continue;
                        };
                        object_shp_frame_counts.insert(upper.clone(), count);
                        shp_files.insert((ShpImageKind::Object, upper.clone()), file.to_string());
                        count
                    }
                };
                for frame in 0..count {
                    needed.insert(ShpSpriteKey {
                        palette_context,
                        type_id: upper.as_str().into(),
                        facing: 0,
                        frame,
                        house_color: *color,
                    });
                }
            }
        }
    }

    // Step 1c'': Firestorm's `[AudioVisual] WebbedInfantry=` image, every
    // frame, for each infantry type with a `Struggle=` record: Firestorm 2.0
    // `InfantryClass::Get_Image_Data` 0x004D9030 draws a struggling man from
    // it (docs/en/ts-webs.md). Absent without webs.
    if let Some(webbed) = rules.and_then(|rules| rules.general.webbed_infantry.as_deref()) {
        let upper = webbed.to_ascii_uppercase();
        for (type_id, color) in &new_objects {
            let struggles = rules
                .and_then(|rules| {
                    rules.animation_sequence_in_category(
                        crate::rules::object_type::ObjectCategory::Infantry,
                        type_id,
                    )
                })
                .and_then(|set| set.infantry_action(crate::rules::infantry_sequence::DO_STRUGGLE))
                .is_some();
            if !struggles {
                continue;
            }
            // VERA-only, experimental (docs/en/picture-model-art.md): a
            // declared picture counts its frames, and the SHP is not opened.
            let picture = object_shp_frame_counts
                .get(&upper)
                .is_none()
                .then(|| picture_routes.as_mut()?.anim_frames(webbed))
                .flatten();
            let count = match (object_shp_frame_counts.get(&upper), picture) {
                (Some(&count), _) => count,
                (None, Some(Some(count))) => {
                    object_shp_frame_counts.insert(upper.clone(), count);
                    count
                }
                (None, Some(None)) => break,
                (None, None) => {
                    let candidates =
                        effect_anim_shp_candidates(webbed, art, theater_ext, theater_name);
                    let Some((file, data)) = find_shp(asset_manager, &candidates) else {
                        break;
                    };
                    let Ok(count) = ShpFile::frame_count_from_bytes(&data) else {
                        break;
                    };
                    object_shp_frame_counts.insert(upper.clone(), count);
                    shp_files.insert((ShpImageKind::Object, upper.clone()), file.to_string());
                    count
                }
            };
            for frame in 0..count {
                needed.insert(ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: upper.as_str().into(),
                    facing: 0,
                    frame,
                    house_color: *color,
                });
            }
        }
    }

    // Step 1d: Pre-load world effect SHPs (warp animations, explosions, etc.)
    // once, at map load. Names come from rules.ini [General]
    // WarpIn=/WarpOut=/WarpAway= — NOT hardcoded. These use anim.pal (effect
    // palette), not unit.pal — tracked in the effect registry so step 2 can
    // pick the correct palette. Only the SHP header is read here.
    let mut registered_effects = EffectRegistry::default();
    let effect_names: Vec<(String, ShpImageKind)> = match previous_atlas {
        None => rules
            .map(|rules| {
                let mut names: Vec<_> = collect_effect_names(rules)
                    .into_iter()
                    .map(|name| (name, ShpImageKind::Animation))
                    .collect();
                let particles: std::collections::BTreeSet<_> = rules
                    .particle_types_iter()
                    .map(|particle| particle.image.clone())
                    .collect();
                names.extend(
                    particles
                        .into_iter()
                        .map(|name| (name, ShpImageKind::Particle)),
                );
                names
            })
            .unwrap_or_default(),
        Some(_) => Vec::new(),
    };
    // Browser build: map load leaves out the picture AnimTypes only object
    // types outside the match name, and a growth registers the ones the
    // world meets first (`sprite_atlas_demand`). SHP AnimTypes are all
    // planned here, as on the desktop.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let (effect_names, deferred_effects) = browser_effect_names(
        effect_names,
        rules,
        previous_atlas,
        &new_objects,
        cell_drawer_type_ids,
        anim_demand,
    );
    for (name, kind) in &effect_names {
        // Use the same resolved Image= and Theater=/NewTheater= filename
        // authority as scheduler binding. Stock cell-drawer rows such as
        // WA01X and TUNTOP01 are theater SHPs (`.TEM` on Temperate maps).
        let candidates = if *kind == ShpImageKind::Animation {
            effect_anim_shp_candidates(name, art, theater_ext, theater_name)
        } else {
            let image = art.map_or_else(
                || name.clone(),
                |art| art.resolve_effective_image_id(name, name),
            );
            art_data::effect_shp_candidates(
                art_data::EffectImageKind::Particle,
                art,
                name,
                &image,
                theater_ext,
                theater_name,
            )
        };
        let required_cell_drawer = *kind == ShpImageKind::Animation
            && cell_drawer_type_ids.contains(&name.to_ascii_uppercase());
        // VERA-only, experimental (docs/en/picture-model-art.md): a type that
        // declares Picture= counts the frames rules binding read from its
        // picture, and its SHP is never opened.
        let picture = art.is_some_and(|art| art.declares_picture(name));
        let found = if picture && *kind == ShpImageKind::Animation {
            art.and_then(|art| art.anim_runtime_config(name))
                .and_then(|config| config.raw_shp_frame_count)
                .and_then(|count| u16::try_from(count).ok())
                .filter(|&count| count > 0)
                .map(|count| (None, Ok(count)))
        } else if picture {
            // A particle image counts its picture's frames, as the effect
            // catalog does (`EffectAssetCatalog::bind`).
            picture_routes
                .as_mut()
                .and_then(|routes| routes.anim_frames(name).flatten())
                .map(|count| (None, Ok(count)))
        } else {
            find_shp(asset_manager, &candidates)
                .map(|(file, data)| (Some(file), ShpFile::frame_count_from_bytes(&data)))
        };
        match found {
            Some((file, counted)) => match counted {
                Ok(raw_count) => {
                    let name_upper = name.to_ascii_uppercase();
                    let scheduler_owned = *kind == ShpImageKind::Animation
                        && art.is_some_and(|registry| {
                            registry.scheduler_anim_types().contains(&name_upper)
                        });
                    let config = art
                        .filter(|_| *kind == ShpImageKind::Animation)
                        .and_then(|registry| registry.anim_runtime_config(name));
                    let shadow = config.is_some_and(|config| config.shadow);
                    // Keep body timing separate from shadow-frame residency.
                    // A frozen scene never spawns combat effects. Preserve
                    // frame counts, palette selection and every explicit key
                    // (buildings, remaps, terrain), skipping only speculative
                    // residency of animations absent from this scene.
                    let resident = *kind != ShpImageKind::Animation
                        || required_cell_drawer
                        || static_animations.is_none_or(|live| live.contains(&name_upper));
                    let count = register_effect_anim_frames(
                        resident.then_some(&mut needed),
                        &mut active_anim_frame_counts,
                        name,
                        raw_count,
                        scheduler_owned,
                        shadow,
                        if *kind == ShpImageKind::Animation {
                            anim_frame_context(config, ShpPaletteContext::GlobalAnim)
                        } else {
                            ShpPaletteContext::Particle
                        },
                    );
                    if *kind == ShpImageKind::Animation {
                        registered_effects
                            .frames
                            .insert(name_upper.clone(), raw_count);
                        registered_effects.type_ids.insert(name.clone());
                    }
                    if let Some(file) = file {
                        shp_files.insert((*kind, name_upper), file.to_string());
                    }
                    log::debug!("Effect anim {}: {} frames from {:?}", name, count, file);
                }
                Err(error) if required_cell_drawer => {
                    return PreparedSpriteAtlas::Abandoned(format!(
                        "bound cell-drawer animation [{name}] failed SHP decode: {error}"
                    ));
                }
                Err(_) => {}
            },
            None if required_cell_drawer => {
                return PreparedSpriteAtlas::Abandoned(format!(
                    "bound cell-drawer animation [{name}] has no SHP asset"
                ));
            }
            None => {}
        }
    }
    // Browser build: the picture AnimTypes still left to growth after this
    // build.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        registered_effects.deferred = deferred_effects;
    }

    // Step 1e: Pre-load the General canopy fallbacks. NPSE Paradrop
    // C2FA75/C2F939 substitutes VehicleParachute for non-infantry.
    // This registers the no-remap GlobalAnim/colour-0 fallback. The live
    // AnimClass remap closure adds SelectedScheme variants for remapped canopies;
    // both use the unit palette here because PARACH sets `AltPalette=`.
    // Configured Ares canopies enter Step 1d through the bound animation roots.
    // That owner supplies their Image=/Theater=/Shadow= bindings.
    let mut parachutes: Vec<&str> = Vec::new();
    if let Some(rules) = rules.filter(|_| previous_atlas.is_none()) {
        parachutes.extend(rules.general.parachute_shp.as_deref());
        if rules.npatch() {
            parachutes.extend(rules.general.vehicle_parachute.as_deref());
        }
    }
    for shp_name in parachutes {
        let candidates = [
            format!("{}.shp", shp_name.to_ascii_lowercase()),
            format!("{}.SHP", shp_name),
        ];
        // VERA-only, experimental (docs/en/picture-model-art.md): an AnimType
        // that declares Picture= counts its picture's frames and draws from
        // it; its SHP is not opened.
        let found = match picture_routes
            .as_mut()
            .and_then(|routes| routes.anim_frames(shp_name))
        {
            Some(Some(count)) => Some((None, Ok(count))),
            Some(None) => {
                log::warn!("Parachute picture {shp_name} has no frames; chute will not render");
                continue;
            }
            None => find_shp(asset_manager, &candidates)
                .map(|(file, data)| (Some(file), ShpFile::frame_count_from_bytes(&data))),
        };
        match found {
            Some((file, counted)) => match counted {
                Ok(frame_count) => {
                    for frame in 0..frame_count {
                        needed.insert(ShpSpriteKey {
                            palette_context: ShpPaletteContext::GlobalAnim,
                            type_id: shp_name.to_ascii_uppercase_smolstr(),
                            facing: 0,
                            frame,
                            house_color: HouseColorIndex(0),
                        });
                    }
                    active_anim_frame_counts.insert(shp_name.to_ascii_uppercase(), frame_count);
                    if let Some(file) = file {
                        shp_files.insert(
                            (ShpImageKind::Animation, shp_name.to_ascii_uppercase()),
                            file.to_string(),
                        );
                    }
                    log::debug!(
                        "Parachute SHP {}: {} frames loaded (unit palette per AltPalette=yes)",
                        shp_name,
                        frame_count
                    );
                }
                Err(_) => log::warn!(
                    "Parachute SHP {} found in MIX but failed to parse",
                    shp_name
                ),
            },
            None => log::warn!(
                "Parachute SHP {} not found in MIX archives — chute will not render",
                shp_name
            ),
        }
    }

    // Step 1f: the airborne infantry shadow, the literal `INFSHDW.SHP`
    // (`0x00825524`) InfantryClass::DrawIt loads on first use and draws at
    // frame 1 ([`INFANTRY_AIR_SHADOW_SHP`]).
    if previous_atlas.is_none() {
        let candidates = ["infshdw.shp".to_string(), "INFSHDW.SHP".to_string()];
        match find_shp(asset_manager, &candidates)
            .and_then(|(file, data)| Some((file, ShpFile::frame_count_from_bytes(&data).ok()?)))
        {
            Some((file, frame_count)) if frame_count > INFANTRY_AIR_SHADOW_FRAME => {
                needed.insert(ShpSpriteKey {
                    palette_context: ShpPaletteContext::GlobalAnim,
                    type_id: INFANTRY_AIR_SHADOW_SHP.into(),
                    facing: 0,
                    frame: INFANTRY_AIR_SHADOW_FRAME,
                    house_color: HouseColorIndex(0),
                });
                shp_files.insert(
                    (ShpImageKind::Animation, INFANTRY_AIR_SHADOW_SHP.to_string()),
                    file.to_string(),
                );
            }
            _ => log::warn!("INFSHDW.SHP frame 1 missing: airborne infantry draw no shadow"),
        }
    }

    // Rules and theater bindings are fixed for this atlas's lifetime; a
    // refresh retains its registered files and resident custom gather frames.
    if previous_atlas.is_none()
        && let Some(rules) = rules
    {
        register_custom_harvest_frames(
            &mut needed,
            &mut shp_files,
            asset_manager,
            rules,
            art,
            theater_ext,
            theater_name,
            picture_routes.as_mut(),
        );
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let effects = previous_atlas.map_or(&registered_effects, |atlas| &atlas.effects);
    // Browser build: a growth's palette and remap choices see the AnimTypes
    // it registers beside the atlas's own.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let merged_effects = previous_atlas.map(|atlas| atlas.effects.merged(&registered_effects));
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let effects = merged_effects.as_ref().unwrap_or(&registered_effects);
    insert_anim_remap_frame_keys(&mut needed, effects, &new_remaps);
    // Browser build: colour remaps the atlas covered before it registered
    // their AnimType draw that type's frames once it does.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if let Some(atlas) = previous_atlas {
        insert_anim_remap_frame_keys(&mut needed, &registered_effects, &atlas.covered_anim_remaps);
    }

    let mut contextual = Vec::new();
    for key in &needed {
        if key.palette_context == ShpPaletteContext::GlobalAnim
            && effects.type_ids.contains(key.type_id.as_str())
        {
            let mut global = key.clone();
            global.house_color = HouseColorIndex(0);
            contextual.push(global.clone());
            let type_id = key.type_id.to_ascii_uppercase();
            let config = art.and_then(|art| art.anim_runtime_config(&type_id));
            if anim_cell_drawer(config, cell_drawer_type_ids.contains(&type_id), phobos) {
                global.palette_context = ShpPaletteContext::AnimCell;
                contextual.push(global);
            }
        }
    }
    needed.extend(contextual);

    if needed.is_empty() && previous_atlas.is_none() {
        log::info!("No SHP sprite entities found");
        return PreparedSpriteAtlas::Unchanged;
    }

    // Step 2: the keys to render — every one at map load, afterwards only those
    // the atlas neither holds nor has found unrenderable. Sorting groups each
    // type's keys so its SHP is decoded whole once.
    let resolved = |key: &ShpSpriteKey| {
        previous_atlas.is_some_and(|atlas| {
            atlas.entries.contains_key(key) || atlas.unrenderable.contains(key)
        })
    };
    let mut new_keys: Vec<ShpSpriteKey> = needed
        .iter()
        .filter(|key| !resolved(key))
        .cloned()
        .collect();
    new_keys.sort_unstable_by(|a, b| sprite_key_order(a).cmp(&sprite_key_order(b)));
    // VERA-only, experimental (docs/en/picture-model-art.md): the picture each
    // new key is drawn from, if any; such a key reads no SHP. Its palette
    // choice still decides its house remap (`key_house_remap`).
    let key_pictures: Vec<Option<PictureSource>> =
        picture_routes.as_ref().map_or_else(Vec::new, |routes| {
            new_keys.iter().map(|key| routes.key(key)).collect()
        });
    let picture_of = |index: usize| key_pictures.get(index).and_then(Option::as_ref);
    log::info!(
        "Sprite atlas: {} already resolved, {} new to render, {} total needed",
        needed.len() - new_keys.len(),
        new_keys.len(),
        needed.len(),
    );

    // Load anim.pal for world effect SHPs. Anim types (explosions, warp flashes,
    // etc.) are drawn with anim.pal, not unit.pal. Init_Game 0x0052BA60
    // converts ANIM.PAL and PALETTE.PAL like every palette load.
    let effect_palette: Option<Palette> = asset_manager
        .get_ref("anim.pal")
        .and_then(|d| Palette::from_bytes(d).ok());
    let bullet_palette = asset_manager
        .get_ref("palette.pal")
        .and_then(|data| Palette::from_bytes(data).ok());
    if effect_palette.is_none() && !effects.type_ids.is_empty() {
        log::warn!("anim.pal not found — world effect SHPs will use unit.pal (wrong colors)");
    }

    // BuildingType TerrainPalette (004612B4, DrawSHP 00705EC7) has the same
    // palette owner as cell-drawer animations. Resolve the rules Image alias.
    // Refresh-local decoding cache; the existing atlas owns all resulting
    // rows and retires them with the scenario. No final-ART Palette reread.
    let mut extra_palettes: HashMap<&str, Option<Palette>> = HashMap::new();
    let mut extra_palette_names = HashMap::new();
    let mut cell_palette_type_ids = cell_drawer_type_ids.clone();
    let mut extra_palette_type_ids = HashSet::new();
    let new_types: HashSet<&str> = new_keys.iter().map(|key| key.type_id.as_str()).collect();
    for type_id in new_types {
        let base = type_id.strip_suffix("_MAKE").unwrap_or(type_id);
        let object = rules.and_then(|rules| rules.object(base));
        let image = object.map_or(base, |object| object.image.as_str());
        if art
            .and_then(|art| art.resolve_metadata_entry(base, image))
            .is_some_and(|entry| entry.terrain_palette)
        {
            cell_palette_type_ids.insert(type_id.to_ascii_uppercase());
        }
        if let Some(name) = object.and_then(|object| object.custom_palette_name()) {
            let palette = extra_palettes.entry(name).or_insert_with(|| {
                rules?
                    .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                    .map(|(_, palette)| palette)
            });
            if palette.is_some() {
                extra_palette_type_ids.insert(type_id.to_ascii_uppercase());
                extra_palette_names.insert(type_id.to_ascii_uppercase(), name);
            }
        }
    }
    // A building part can be registered independently of its body. Destroy
    // animations can even outlive it and carry their own frozen group.
    let explicit_palette = |context| match context {
        ShpPaletteContext::ExtraScheme(palette) => Some(interner?.resolve(palette)),
        ShpPaletteContext::BuildingScheme(owner) => rules?
            .object_list
            .get(owner.0 as usize)?
            .custom_palette_name(),
        _ => None,
    };
    for key in &new_keys {
        if let Some(name) = explicit_palette(key.palette_context) {
            extra_palettes.entry(name).or_insert_with(|| {
                rules?
                    .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                    .map(|(_, palette)| palette)
            });
        }
    }
    let mut custom_palette_files: HashMap<String, Option<Palette>> = HashMap::new();
    let mut custom_palettes = CustomPalettes::default();
    for key in &new_keys {
        custom_palettes.register(key, rules, art, theater_ext, phobos, &mut |file| {
            custom_palette_files
                .entry(file.to_owned())
                .or_insert_with(|| {
                    asset_manager
                        .get_ref(file)
                        .and_then(|data| Palette::from_bytes(data).ok())
                })
                .is_some()
        });
    }
    let palette_choices: Vec<SpritePaletteChoice> = new_keys
        .iter()
        .map(|key| {
            let extra_available = match key.palette_context {
                ShpPaletteContext::ExtraScheme(_) | ShpPaletteContext::BuildingScheme(_) => {
                    explicit_palette(key.palette_context)
                        .and_then(|name| extra_palettes.get(name))
                        .is_some_and(Option::is_some)
                }
                _ => !extra_palette_type_ids.is_empty(),
            };
            sprite_palette_for_key(
                key,
                art,
                &effects.type_ids,
                &cell_palette_type_ids,
                extra_available.then_some(&extra_palette_type_ids),
                &custom_palettes,
                phobos,
            )
        })
        .collect();
    if cell_palette.is_none() && palette_choices.contains(&SpritePaletteChoice::CellIso) {
        return PreparedSpriteAtlas::Abandoned(
            "terrain-attached animations require the active theater ISO palette".to_string(),
        );
    }
    if bullet_palette.is_none() && palette_choices.contains(&SpritePaletteChoice::Bullet) {
        return PreparedSpriteAtlas::Abandoned(
            "visible projectiles require PALETTE.PAL".to_string(),
        );
    }
    if effect_palette.is_none()
        && new_keys.iter().zip(&palette_choices).any(|(key, choice)| {
            *choice != SpritePaletteChoice::AresCustom
                && matches!(
                    key.palette_context,
                    ShpPaletteContext::BulletAnim
                        | ShpPaletteContext::AnimPalette
                        | ShpPaletteContext::Harvest
                )
        })
    {
        return PreparedSpriteAtlas::Abandoned(
            "literal animation palettes require ANIM.PAL".to_string(),
        );
    }

    // What the raster needs for each key, decided here, so its frames can be
    // drawn without the simulation, Rules or the asset manager.
    let mut raster = ShpRasterWork {
        keys: Vec::with_capacity(new_keys.len()),
        sources: Vec::new(),
        render_palettes: Vec::new(),
        // A refresh registers rows in a copy that is installed only with its
        // sprites, so an abandoned refresh leaves the atlas as it was.
        rows: previous_atlas
            .map(|atlas| atlas.palettes.registry())
            .unwrap_or_default(),
        harvest_overlay: None,
        max_rows: max_texture_dimension_2d,
    };
    let mut render_palette_rows: HashMap<
        (SpritePaletteChoice, &str, Option<HouseColorIndex>),
        usize,
    > = HashMap::new();
    let mut prepared_pictures = crate::render::picture_atlas::PreparedPictures::default();
    let mut picture_batches = std::collections::VecDeque::new();
    let mut picture_unrenderable = Vec::new();
    // VERA-only, experimental (docs/en/picture-model-art.md): each picture key's
    // frame, one the atlas holds or one drawn here, once for every key that
    // draws it; the key's own house colour, offsets and Z shape are its
    // entry's. Its frame is chosen from its picture's frame count as
    // render_shp_frame chooses an SHP's.
    if let (Some(art), Some(routes)) = (art, picture_routes.as_mut()) {
        use crate::render::picture_atlas::{HouseColor, PictureFrameId, PictureKey};
        let mut new_frames: Vec<(PictureFrameId, &PictureSource)> = Vec::new();
        let mut new_frame_ids = HashSet::new();
        for (index, key) in new_keys.iter().enumerate() {
            let Some(source) = picture_of(index) else {
                continue;
            };
            let house = (key_house_remap(key, palette_choices[index])
                && key.house_color != crate::rules::house_colors::NO_REMAP)
                .then_some(key.house_color);
            let infantry = shp_key_is_infantry(key, rules);
            let frame = crate::render::picture_atlas::picture_file(
                source,
                art,
                asset_manager,
                theater_name,
            )
            .and_then(|file| {
                let count = routes.frame_count(source)?;
                Some(PictureFrameId {
                    file,
                    size: source.decl.size,
                    frame: shp_frame_index(key, usize::from(count), infantry)?,
                    deferred: house.is_some(),
                })
            });
            let Some(frame) = frame else {
                picture_unrenderable.push(key.clone());
                continue;
            };
            match previous_atlas.and_then(|atlas| atlas.picture_frames.get(&frame)) {
                Some(None) => {
                    picture_unrenderable.push(key.clone());
                    continue;
                }
                Some(Some(_)) => {}
                None => {
                    if new_frame_ids.insert(frame.clone()) {
                        new_frames.push((frame.clone(), source));
                    }
                }
            }
            let kind = key.palette_context.image_kind();
            let draw_offsets = if kind == ShpImageKind::Projectile
                || key.palette_context == ShpPaletteContext::Harvest
            {
                (0, 0)
            } else {
                art_draw_offsets(Some(art), &key.type_id, kind)
            };
            prepared_pictures.keys.push(PictureKey {
                key: key.clone(),
                frame,
                draw_offsets,
                // Retail building bodies and Buildup frames are stored with
                // the extended format bit, so BUILDNGZ shapes their Z
                // (`0x00490B90`, `0x0043D290`); a building's pictures keep
                // that Z shape (docs/en/picture-model-art.md).
                extended: shp_key_is_building_body(key, rules),
                house,
            });
        }
        if browser_pictures {
            picture_batches =
                PictureBatch::plan(new_frames, asset_manager, PictureBatch::DECODE_BUDGET);
        } else {
            // The new frames' pictures, decoded side by side, then the frames
            // drawn side by side: a file group at a time, each group's decoded
            // pictures released once its frames are drawn
            // (`PICTURE_DECODE_CHUNK_BYTES`). Without a bound the group is
            // every file.
            let mut file_order: Vec<crate::render::picture_atlas::PictureFile> = Vec::new();
            let mut file_frames: HashMap<_, Vec<usize>> = HashMap::new();
            let mut file_bytes: Vec<u64> = Vec::new();
            for (index, (frame, source)) in new_frames.iter().enumerate() {
                let file = (frame.file.clone(), frame.size);
                if let Some(frames) = file_frames.get_mut(&file) {
                    frames.push(index);
                    continue;
                }
                // A picture's decoded frames at game pixels: the canvas as
                // declared (192 square when it is not), 5 bytes a pixel.
                let canvas = source
                    .decl
                    .size
                    .map_or([192, 192], |size| size.map(i32::unsigned_abs));
                let count = routes.frame_count(source).map_or(1, u64::from);
                file_bytes.push(
                    count
                        .saturating_mul(u64::from(canvas[0]))
                        .saturating_mul(u64::from(canvas[1]))
                        .saturating_mul(5),
                );
                file_frames.insert(file.clone(), vec![index]);
                file_order.push(file);
            }
            let chunks = picture_decode_chunks(&file_bytes, PICTURE_DECODE_CHUNK_BYTES);
            let mut drawn: Vec<Option<crate::render::picture_atlas::PictureFrame>> =
                (0..new_frames.len()).map(|_| None).collect();
            // VERA-only, experimental (docs/en/zoom-one-pass.md): what streams each
            // new frame's file at its own resolution, for a camera zoomed in.
            let mut hd_by_file = HashMap::new();
            #[cfg(picture_budget)]
            let mut redraw_by_file = HashMap::new();
            for range in &chunks {
                let files = &file_order[range.clone()];
                let mut indices: Vec<usize> = files
                    .iter()
                    .flat_map(|file| file_frames[file].iter().copied())
                    .collect();
                indices.sort_unstable();
                pictures.prefetch(
                    indices.iter().map(|&index| new_frames[index].1),
                    art,
                    asset_manager,
                    theater_name,
                );
                let chunk_drawn = crate::sim::parallel::map(&indices, |&index| {
                    let (frame, source) = &new_frames[index];
                    let house = if frame.deferred {
                        HouseColor::Deferred
                    } else {
                        HouseColor::Own
                    };
                    pictures.frame(source, frame.frame, house)
                });
                for (&index, frame) in indices.iter().zip(chunk_drawn) {
                    drawn[index] = frame;
                }
                for file in files {
                    let first = file_frames[file][0];
                    if let Some(hd) = pictures.hd_source(new_frames[first].1) {
                        hd_by_file.insert(file.clone(), hd);
                    }
                    #[cfg(picture_budget)]
                    if let Some(redraw) = pictures.redraw_source(new_frames[first].1) {
                        redraw_by_file.insert(file.clone(), redraw);
                    }
                }
                if chunks.len() > 1 {
                    pictures.release(
                        indices.iter().map(|&index| new_frames[index].1),
                        files.iter().collect(),
                    );
                }
            }
            let mut hd_files = HashSet::new();
            for (frame, _) in &new_frames {
                let file = (frame.file.clone(), frame.size);
                if !hd_files.insert(file.clone()) {
                    continue;
                }
                // The picture budget draws a frame again from its file once
                // it emptied the frame's page (`sprite_atlas_budget.rs`).
                #[cfg(picture_budget)]
                if let Some((bytes, canvas)) = redraw_by_file.remove(&file) {
                    prepared_pictures.redraw.push((file.clone(), bytes, canvas));
                }
                if let Some(hd) = hd_by_file.remove(&file) {
                    prepared_pictures.hd_sources.push((file, hd));
                }
            }
            let mut empty = HashSet::new();
            for ((id, _), drawn) in new_frames.into_iter().zip(drawn) {
                match drawn {
                    Some(drawn) => prepared_pictures.frames.push((id, drawn)),
                    None => {
                        empty.insert(id);
                    }
                }
            }
            prepared_pictures.keys.retain(|key| {
                let drawn = !empty.contains(&key.frame);
                if !drawn {
                    picture_unrenderable.push(key.key.clone());
                }
                drawn
            });
            prepared_pictures.empty = empty.into_iter().collect();
        }
        if !prepared_pictures.frames.is_empty() || !picture_batches.is_empty() {
            prepared_pictures.ramps = crate::render::picture_atlas::ramp_strip(
                rules.map_or(&HouseColorRamps::default(), |rules| {
                    &rules.house_color_ramps
                }),
            );
        }
    }
    // The decoded pictures are done with; freeing a map's worth of them takes
    // a while, so a worker does it.
    // On Android they go now, and the allocator's freed pages with them: the
    // atlas upload that follows must not stack on this stage's memory.
    #[cfg(target_os = "android")]
    {
        drop(pictures);
        crate::util::android_memory::release_free_memory();
    }
    #[cfg(target_os = "horizon")]
    {
        drop(pictures);
    }
    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    if prepared_pictures.frames.is_empty() {
        drop(pictures);
    } else {
        crate::sim::parallel::drop_on_pool(pictures);
    }
    for (index, (key, palette_choice)) in new_keys.into_iter().zip(palette_choices).enumerate() {
        // VERA-only, experimental (docs/en/picture-model-art.md): a key whose
        // art declares Picture= draws from its picture, never from an SHP.
        if art.is_some() && picture_of(index).is_some() {
            continue;
        }
        let projectile = key.palette_context.is_projectile();
        let kind = key.palette_context.image_kind();
        let same_source = raster.keys.last().is_some_and(|last| {
            last.key.type_id == key.type_id && last.key.palette_context.image_kind() == kind
        });
        if !same_source {
            let file = if projectile {
                projectile_files
                    .get(key.type_id.as_str())
                    .map(|(file, _)| file.as_str())
            } else {
                shp_files
                    .get(&(kind, key.type_id.to_ascii_uppercase()))
                    .map(String::as_str)
            };
            // Object key collection already decoded this exact source for
            // Infantry admission or Structure/Unit shadow-frame registration.
            // Reuse it instead of decoding the same file a second time.
            let mut source = match object_sources.remove(&(kind, key.type_id.to_string())) {
                Some(decoded) => decoded.map(ShpRasterSource::Decoded),
                None => find_shp_source(
                    asset_manager,
                    &key.type_id,
                    file,
                    theater_ext,
                    theater_name,
                    rules,
                    art,
                    kind,
                )
                .map(ShpRasterSource::Found),
            };
            if projectile && let Some(source) = &mut source {
                // BulletDraw468090 has no AnimType/Techno XDrawOffset consumer.
                source.clear_draw_offsets();
            }
            raster.sources.push(source);
        }
        let (pal, extra_name): (&Palette, &str) = match palette_choice {
            SpritePaletteChoice::Anim => (effect_palette.as_ref().unwrap_or(palette), ""),
            SpritePaletteChoice::Unit => (palette, ""),
            SpritePaletteChoice::CellIso => (
                cell_palette.expect("cell-drawer palette was validated before atlas rendering"),
                "",
            ),
            SpritePaletteChoice::Bullet => (
                bullet_palette.as_ref().expect("bullet palette validated"),
                "",
            ),
            SpritePaletteChoice::ExtraBuilding => {
                let name = explicit_palette(key.palette_context).unwrap_or_else(|| {
                    extra_palette_names[key.type_id.to_ascii_uppercase().as_str()]
                });
                let palette = extra_palettes[name]
                    .as_ref()
                    .expect("chosen only when loaded");
                (palette, name)
            }
            SpritePaletteChoice::AresCustom => {
                let name = custom_palettes
                    .file(&key)
                    .expect("chosen only when registered");
                let palette = custom_palette_files[name]
                    .as_ref()
                    .expect("registered only when loaded");
                (palette, name)
            }
        };
        let custom_palette = matches!(palette_choice, SpritePaletteChoice::AresCustom);
        let house_remap = key_house_remap(&key, palette_choice);
        let remap = (house_remap && key.house_color != crate::rules::house_colors::NO_REMAP)
            .then_some(key.house_color);
        let palette = *render_palette_rows
            .entry((palette_choice, extra_name, remap))
            .or_insert_with(|| {
                raster
                    .render_palettes
                    .push(shp_render_palette(pal, house_remap, &key, rules).into_owned());
                raster.render_palettes.len() - 1
            });
        raster.keys.push(ShpRasterKey {
            infantry: shp_key_is_infantry(&key, rules),
            required: cell_drawer_type_ids.contains(&key.type_id.to_ascii_uppercase()),
            source: raster.sources.len() - 1,
            palette,
            custom_palette,
            key,
        });
    }

    // Step 2b: Render the harvest overlay frames once harvesters exist. Uses
    // anim.pal (effect palette) — no house color remap.
    let load_harvest_overlay =
        !previous_atlas.is_some_and(|atlas| atlas.harvest_overlay_loaded) && has_miners;
    if load_harvest_overlay {
        raster.harvest_overlay = harvest_overlay_source(asset_manager);
    }

    PreparedSpriteAtlas::Raster(
        raster,
        ShpAtlasUpload {
            started,
            initial: previous_atlas.is_none(),
            registered_effects,
            make_frame_counts,
            active_anim_frame_counts,
            object_shp_frame_counts,
            building_type_bounds,
            shp_files,
            projectile_files,
            new_objects,
            new_remaps,
            load_harvest_overlay,
            pictures: prepared_pictures,
            picture_batches,
            picture_unrenderable,
        },
    )
}

/// Whether `key` draws a building's body or its Buildup (`TYPE_MAKE`), the
/// frames the extended walker shapes with BUILDNGZ.
fn shp_key_is_building_body(key: &ShpSpriteKey, rules: Option<&RuleSet>) -> bool {
    let type_id = key.type_id.strip_suffix("_MAKE").unwrap_or(&key.type_id);
    key.palette_context.image_kind() == ShpImageKind::Object
        && rules
            .and_then(|rules| rules.object(type_id))
            .is_some_and(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            })
}

/// Whether `key`'s frames take its house colour through `palette_choice`.
/// 0x00627590 builds each scheme with ColorScheme's constructor (0x0068C710),
/// which writes the colour's ramp over indices 16..31.
fn key_house_remap(key: &ShpSpriteKey, palette_choice: SpritePaletteChoice) -> bool {
    match key.palette_context {
        ShpPaletteContext::Legacy => palette_choice != SpritePaletteChoice::CellIso,
        _ => matches!(
            palette_choice,
            SpritePaletteChoice::Unit | SpritePaletteChoice::ExtraBuilding
        ),
    }
}

/// Browser build: the world-effect names this build registers
/// ([`crate::render::sprite_atlas_demand`]), and the picture AnimTypes left
/// to growth once it is done (upper-case name to the name as the rules
/// spell it). Map load takes the desktop build's `names` without the
/// picture AnimTypes only object types outside the match name, unless one
/// is live already or a terrain cell drawer; an AnimType drawn from an SHP
/// is always taken, as on the desktop. A growth takes, of the AnimTypes map
/// load left out, those of the world's live AnimClass objects and those its
/// new object types name. A build with no match (`match_types` None) takes
/// `names` as they are.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn browser_effect_names(
    names: Vec<(String, ShpImageKind)>,
    rules: Option<&RuleSet>,
    previous_atlas: Option<&SpriteAtlas>,
    new_objects: &HashSet<(String, HouseColorIndex)>,
    cell_drawer_type_ids: &HashSet<String>,
    demand: &crate::render::sprite_atlas_demand::AnimDemand,
) -> (Vec<(String, ShpImageKind)>, HashMap<String, String>) {
    let mut left_to_growth = previous_atlas
        .map(|atlas| atlas.effects.deferred.clone())
        .unwrap_or_default();
    let (Some(rules), Some(match_types)) = (rules, demand.match_types.as_ref()) else {
        return (names, left_to_growth);
    };
    let Some(atlas) = previous_atlas else {
        let mut deferred = crate::render::sprite_atlas_demand::deferred_anims(
            rules,
            match_types,
            // A cell drawer is required (a missing one abandons the build),
            // and a name that is also an object type may draw through the
            // effect palette as that type. Only a picture is left out
            // (`deferred_anims`): an AnimType the effect loop below reads
            // from its SHP is planned here as on the desktop.
            |name| cell_drawer_type_ids.contains(name) || rules.object(name).is_some(),
        );
        for live in &demand.live {
            deferred.remove(&live.to_ascii_uppercase());
        }
        let names = names
            .into_iter()
            .filter(|(name, kind)| {
                let upper = name.to_ascii_uppercase();
                let keep = *kind != ShpImageKind::Animation || !deferred.contains(&upper);
                if !keep {
                    left_to_growth.insert(upper, name.clone());
                }
                keep
            })
            .collect();
        return (names, left_to_growth);
    };
    let new_types: std::collections::BTreeSet<&str> = new_objects
        .iter()
        .map(|(type_id, _)| type_id.as_str())
        .collect();
    let object_anims = new_types
        .into_iter()
        .filter_map(|type_id| rules.object(type_id))
        .flat_map(|object| crate::render::sprite_atlas_demand::object_anim_names(rules, object));
    let mut grown = names;
    for name in demand.live.iter().cloned().chain(object_anims) {
        if !atlas
            .effects
            .deferred
            .contains_key(&name.to_ascii_uppercase())
        {
            continue;
        }
        // Looked for now, found or not: it asks for no growth again.
        if let Some(spelled) = left_to_growth.remove(&name.to_ascii_uppercase()) {
            grown.push((spelled, ShpImageKind::Animation));
        }
    }
    (grown, left_to_growth)
}
