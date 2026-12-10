//! Random-map generation preparation and immutable preview rules projection.
//!
//! Shared between process-level multiplayer rules agreement (`process_assets`),
//! headless map generation (`random_map_file`), and the Skirmish/Network random
//! map dialog (`shell_random_map`).

/// Immutable projection of the process owner's Rules/ART for one generation.
/// Dropping the job retires only this view, not the live Rules registry.
pub(crate) struct RandomMapPreviewRules {
    pub(crate) rules: crate::rules::ruleset::RuleSet,
}

impl RandomMapPreviewRules {
    pub(crate) fn from_processed(
        owner: &crate::rules::process_owner::NativeRulesProcessOwner,
        processed: &crate::rules::native_processing::ProcessedRulesLayers,
        assets: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
    ) -> Option<Self> {
        let mut rules = crate::rules::ruleset::RuleSet::from_processed_rules(processed).ok()?;
        // ARTMD is read the way the game's Rules were (`ares_switch::ares_way`).
        let _ares_way = crate::rules::ares_switch::read_ares_way(rules.reads_ares_way());
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
            owner.fixed_art(),
        ));
        // TerrainRead71DFD0..71E02A retains historical SHP/header defaults,
        // then Rules RadarColor. Preview641602 consumes that final type RGB,
        // independently of the image InitTheater later makes resident.
        rules.bind_terrain_assets(
            assets,
            theater_ext,
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
        );
        Some(Self { rules })
    }
}

/// What colouring a generated map's preview reads besides the map: the
/// generation's theater, terrain rules and Rules projection.
pub(crate) struct RandomMapPreviewInputs<'a> {
    pub(crate) theater: &'a crate::map::theater::TheaterData,
    pub(crate) terrain_rules: &'a crate::rules::terrain_rules::TerrainRules,
    pub(crate) preview_rules: Option<&'a RandomMapPreviewRules>,
}

/// Plain generation inputs resolved on the app thread before the worker is
/// spawned. This is the production preparation boundary used by both live UI
/// generation and the retail lifecycle proof.
pub(crate) struct PreparedRandomMapGeneration {
    pub(crate) theater: crate::map::theater::TheaterData,
    pub(crate) terrain_rules: crate::rules::terrain_rules::TerrainRules,
    pub(crate) preview_rules: Option<RandomMapPreviewRules>,
    pub(crate) settings: crate::map::rmg::RmgSettings,
    pub(crate) resolved_inputs: crate::map::rmg::build::ResolvedTheaterInputs,
    pub(crate) blocks: crate::map::rmg::theater_blocks::TheaterTileBlocks,
    pub(crate) tech_types: Vec<crate::map::rmg::phases::tech_buildings::TechType>,
    /// Ares.dll is loaded for this generation: the game is read the Ares way
    /// (the Rules owner's `reads_ares_way`).
    pub(crate) ares: bool,
    /// The resolved Ares `[Urban]` lists; empty unless [`Self::ares`].
    pub(crate) urban_catalog: crate::map::rmg::phases::urban_areas::UrbanCatalog,
}

impl PreparedRandomMapGeneration {
    /// What `rasterise_random_map` reads from this generation.
    pub(crate) fn preview_inputs(&self) -> RandomMapPreviewInputs<'_> {
        RandomMapPreviewInputs {
            theater: &self.theater,
            terrain_rules: &self.terrain_rules,
            preview_rules: self.preview_rules.as_ref(),
        }
    }

    pub(crate) fn into_preview_rules(self) -> Option<RandomMapPreviewRules> {
        self.preview_rules
    }

    pub(crate) fn take_preview_rules(&mut self) -> Option<RandomMapPreviewRules> {
        self.preview_rules.take()
    }

    /// These are the same resolved generation inputs, including the process
    /// Powerups table that the generated scenario inherits. Projection consumes
    /// no RNG and never mutates the live Rules owner.
    pub(crate) fn multiplayer_digest(&self) -> String {
        let mut bytes = b"VERA20k RMG dependencies v2\0".to_vec();
        bytes.extend_from_slice(self.settings.multiplayer_digest(self.ares).as_bytes());
        // Retained rows may differ despite identical current source text.
        // These are the land-derived inputs that generation actually consumes.
        bytes.extend(self.resolved_inputs.wheel_impassable.map(u8::from));
        for facts in &self.resolved_inputs.overlay_zones {
            bytes.extend([
                facts.land,
                u8::from(facts.early_land),
                facts.zone_type.unwrap_or(0xFF),
            ]);
        }
        bytes.extend_from_slice(crate::util::sha256::sha256_hex(&self.theater.ini_data).as_bytes());
        bytes.extend_from_slice(self.blocks.multiplayer_digest().as_bytes());
        for technology in &self.tech_types {
            bytes.extend_from_slice(&(technology.name.len() as u64).to_le_bytes());
            bytes.extend_from_slice(technology.name.as_bytes());
            bytes.extend_from_slice(&(technology.footprint.len() as u64).to_le_bytes());
            for (x, y) in &technology.footprint {
                bytes.extend_from_slice(&x.to_le_bytes());
                bytes.extend_from_slice(&y.to_le_bytes());
            }
        }
        bytes.push(u8::from(self.preview_rules.is_some()));
        if let Some(preview) = &self.preview_rules {
            let powerups = &preview.rules.powerups;
            for slot in 0..crate::rules::powerups::POWERUP_COUNT {
                bytes.extend_from_slice(&powerups.weights[slot].to_le_bytes());
                bytes.extend_from_slice(&powerups.animation_index(slot).to_le_bytes());
                bytes.push(u8::from(powerups.over_water[slot]));
                bytes.extend_from_slice(&powerups.magnitudes[slot].bits().to_le_bytes());
            }
        }
        crate::util::sha256::sha256_hex(&bytes)
    }
}

/// Actual dialog generation mutates the one Rules owner at the native cache
/// boundary. Network agreement only inspects prospective generation inputs.
pub(crate) enum RandomMapRulesPreparation<'a> {
    #[cfg(test)]
    ReadOnly(Option<&'a crate::rules::process_owner::NativeRulesProcessOwner>),
    NetworkAgreement(Option<&'a crate::rules::process_owner::NativeRulesProcessOwner>),
    NetworkGeneration(Option<&'a mut crate::rules::process_owner::NativeRulesProcessOwner>),
    Generation {
        owner: Option<&'a mut crate::rules::process_owner::NativeRulesProcessOwner>,
        reinitialize: bool,
    },
}

pub(crate) fn prepare_random_map_generation(
    asset_manager: &mut crate::assets::asset_manager::AssetManager,
    options: &crate::map::rmg::RmgOptions,
    preparation: RandomMapRulesPreparation<'_>,
    mode_rules_override: Option<&crate::rules::ini_parser::IniFile>,
) -> Option<PreparedRandomMapGeneration> {
    let mut settings = crate::map::rmg::RmgSettings::load(asset_manager);
    let theater_name = crate::map::rmg::emit::theater_name(options.theater);
    // VERA: a network room's players make one map, and agree on its inputs,
    // from the original terrain files (`theater::network_terrain_files`).
    let network = matches!(
        preparation,
        RandomMapRulesPreparation::NetworkAgreement(_)
            | RandomMapRulesPreparation::NetworkGeneration(_)
    );
    let Some(theater) =
        crate::map::theater::load_theater_for_play(asset_manager, theater_name, network)
    else {
        log::warn!("random map: theater {theater_name} unavailable");
        return None;
    };
    let prospective_rules = match &preparation {
        #[cfg(test)]
        RandomMapRulesPreparation::ReadOnly(Some(owner)) => Some(
            owner
                .random_map_preview_projection(mode_rules_override, theater_name)
                .ok()?,
        ),
        RandomMapRulesPreparation::NetworkAgreement(Some(owner)) => Some(
            owner
                .network_random_map_preview_projection(mode_rules_override, theater_name)
                .ok()?,
        ),
        _ => None,
    };
    let native_rules = match preparation {
        #[cfg(test)]
        RandomMapRulesPreparation::ReadOnly(owner) => owner,
        RandomMapRulesPreparation::NetworkAgreement(owner) => owner,
        RandomMapRulesPreparation::NetworkGeneration(owner) => {
            if let Some(owner) = owner {
                if let Err(error) =
                    owner.prepare_network_random_map_preview(mode_rules_override, theater_name)
                {
                    log::warn!("Network random-map Rules preparation failed: {error}");
                    return None;
                }
                Some(&*owner)
            } else {
                None
            }
        }
        RandomMapRulesPreparation::Generation {
            owner,
            reinitialize,
        } => {
            if let Some(owner) = owner {
                if let Err(error) = owner.prepare_random_map_preview(
                    mode_rules_override,
                    theater_name,
                    reinitialize,
                ) {
                    log::warn!("Random-map Rules preparation failed: {error}");
                    return None;
                }
                Some(&*owner)
            } else {
                None
            }
        }
    };
    let processed = prospective_rules
        .as_ref()
        .or_else(|| native_rules.and_then(|owner| owner.prepared_random_map_rules()));
    let tech_types = match (native_rules, processed) {
        (Some(owner), Some(processed)) => crate::map::rmg::tech_catalog::resolve(
            processed.neutral_tech_buildings(),
            owner.fixed_art(),
        ),
        _ => Vec::new(),
    };
    // Ares.dll is loaded when the game is read the Ares way, the shell's
    // answer (`NativeRulesProcessOwner::reads_ares_way`).
    let ares = native_rules.is_some_and(|owner| owner.reads_ares_way());
    let urban_catalog = if ares {
        match (native_rules, processed) {
            (Some(owner), Some(processed)) => crate::map::rmg::tech_catalog::resolve_ares_urban(
                &settings,
                processed,
                owner.fixed_art(),
            ),
            _ => Default::default(),
        }
    } else {
        Default::default()
    };
    let preview_rules = if let Some((owner, processed)) = native_rules.zip(processed) {
        Some(RandomMapPreviewRules::from_processed(
            owner,
            processed,
            asset_manager,
            theater.extension,
        )?)
    } else {
        None
    };
    // VERA: the theater's civilian buildings, for an opted-in Urban Presence;
    // the load resolves the same list from the same Rules and art.
    if options.wants_vera_catalog()
        && let Some((owner, preview)) = native_rules.zip(preview_rules.as_ref())
    {
        settings.vera_urban = crate::map::rmg::tech_catalog::resolve_vera_urban(
            &preview.rules,
            owner.fixed_art(),
            &tech_types,
            &settings.extras,
            theater.extension,
            theater_name,
            options.seed_u16(),
            |file| asset_manager.contains(file),
        );
    }
    let terrain_rules = preview_rules
        .as_ref()
        .map(|preview| preview.rules.terrain_rules.clone())
        .unwrap_or_default();
    let cliff_back_impassability = preview_rules.as_ref().map_or_else(
        || crate::rules::ruleset::GeneralRules::default().cliff_back_impassability,
        |preview| preview.rules.general.cliff_back_impassability,
    );
    let empty_overlays = crate::rules::overlay_types::OverlayTypeRegistry::empty();
    let resolved_inputs = crate::map::rmg::build::ResolvedTheaterInputs::from_theater(
        &theater,
        &terrain_rules,
        preview_rules
            .as_ref()
            .map_or(&empty_overlays, |preview| preview.rules.overlay_registry()),
        cliff_back_impassability,
        &settings.extras,
    );
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let blocks =
        crate::map::rmg::theater_blocks::TheaterTileBlocks::build(&theater.lookup, |name| {
            asset_manager.get_ref(name)
        });
    // The browser build's: each TMP read for its block alone, not kept.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let blocks =
        crate::map::rmg::theater_blocks::TheaterTileBlocks::build_shared(&theater.lookup, |name| {
            asset_manager.get_shared(name)
        });
    // The launch load refuses the same theater with this message
    // (app/loading/init.rs). Here the refusal reaches the player as the
    // dialog's generate-failed note (`fail_generate`), as the refusals above
    // do; the note is one fixed sentence, so the missing piece is logged.
    if let Some(missing) =
        blocks.missing_cliff_tile(&theater.lookup, resolved_inputs.ids.cliffs.cliff_set)
    {
        log::warn!("random map: {missing}");
        return None;
    }
    Some(PreparedRandomMapGeneration {
        theater,
        terrain_rules,
        preview_rules,
        settings,
        resolved_inputs,
        blocks,
        tech_types,
        ares,
        urban_catalog,
    })
}
