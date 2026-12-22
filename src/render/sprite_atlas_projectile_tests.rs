use super::*;
use crate::assets::asset_manager::MediaArchiveMode;
use crate::rules::ini_parser::IniFile;
use serde_json::Value;

fn native() -> &'static Value {
    crate::test_fixture::json("tools/projectile_oracle/bridge_render_inputs.json")
}

fn rules(rules: &str, art: &str) -> RuleSet {
    let art = IniFile::from_str(art);
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(rules), &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

fn simple_rules(art: &str) -> RuleSet {
    rules(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nPrimary=105mm\n[105mm]\nProjectile=Cannon\n[Cannon]\nImage=120MM\n",
        art,
    )
}

/// An Ares mod gives `[SeitaadMissileP] Image=NANOBALLSM` an AnimType with
/// `CustomPalette=`. Hook 0x468379 gives the bullet that palette in every
/// bullet context, but only when its Image is an AnimType (Find 1000D3E0);
/// hook 0x4232CE gives an anim its own only when it has no scheme of its own
/// and no AltPalette (0x4232AB, 0x4232D8). The name opens with its first
/// `~~~` as the theater extension and no `.pal` added
/// (CustomPalette::LoadFromINI 10076160).
#[test]
fn ares_custom_palette_reaches_bullets_and_plain_anims_only() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[Animations]\n0=NANOBALLSM\n1=ALTANIM\n\
         [VehicleTypes]\n0=SEITAAD\n\
         [SEITAAD]\nPrimary=SeitaadMissile\nSecondary=LooseMissile\n\
         [SeitaadMissile]\nProjectile=SeitaadMissileP\n\
         [SeitaadMissileP]\nImage=NANOBALLSM\n\
         [LooseMissile]\nProjectile=LooseP\n[LooseP]\nImage=LOOSE\n",
        "[NANOBALLSM]\nCustomPalette=axes~~~.pal\n\
         [ALTANIM]\nCustomPalette=alt~~~~~~\nAltPalette=yes\n\
         [LOOSE]\nCustomPalette=axes~~~.pal\n",
    );
    let key = |palette_context, type_id: &str| ShpSpriteKey {
        palette_context,
        type_id: type_id.into(),
        facing: 0,
        frame: 0,
        house_color: crate::rules::house_colors::NO_REMAP,
    };
    let bullets = [
        ShpPaletteContext::BulletDefault,
        ShpPaletteContext::BulletAnim,
        ShpPaletteContext::BulletFirer,
    ]
    .map(|context| key(context, "SeitaadMissileP"));
    let anim = key(ShpPaletteContext::GlobalAnim, "NANOBALLSM");
    let schemed = key(ShpPaletteContext::AnimScheme, "NANOBALLSM");
    let alt = key(ShpPaletteContext::GlobalAnim, "ALTANIM");
    let loose = key(ShpPaletteContext::BulletDefault, "LooseP");
    let mut custom = CustomPalettes::default();
    let mut opened = Vec::new();
    for key in bullets.iter().chain([&anim, &schemed, &alt, &loose]) {
        custom.register(
            key,
            Some(&rules),
            Some(rules.art()),
            "sno",
            false,
            &mut |file| {
                opened.push(file.to_owned());
                true
            },
        );
    }
    assert_eq!(opened, ["axessno.pal", "axessno.pal", "altsno~~~"]);
    let empty = HashSet::new();
    let choose =
        |key| sprite_palette_for_key(key, Some(rules.art()), &empty, &empty, None, &custom, false);
    for key in &bullets {
        assert_eq!(
            choose(key),
            SpritePaletteChoice::AresCustom,
            "{:?}",
            key.palette_context
        );
    }
    assert_eq!(choose(&anim), SpritePaletteChoice::AresCustom);
    assert_eq!(choose(&schemed), SpritePaletteChoice::Unit);
    assert_eq!(choose(&alt), SpritePaletteChoice::Unit);
    assert_eq!(choose(&loose), SpritePaletteChoice::Bullet);
}

#[test]
fn phobos_tiled_anim_prefers_its_custom_palette_or_falls_back_to_anim_pal() {
    let rules = rules(
        "[General]\nPhobos=yes\n[Animations]\n0=TILEDANIM\n1=PLAIN\n2=VEINS\n",
        "[TILEDANIM]\nTiled=yes\nCustomPalette=axes~~~.pal\n\
         [PLAIN]\nCustomPalette=axes~~~.pal\n\
         [VEINS]\nTiled=yes\nIsVeins=yes\nCustomPalette=axes~~~.pal\n",
    );
    assert!(rules.phobos());
    assert!(
        !rules.ares(),
        "CustomPalette= is Phobos-only here and must not turn Ares on"
    );
    let key = tiled_anim_key("TILEDANIM", 0);
    assert_eq!(key.palette_context, ShpPaletteContext::AnimPalette);

    let mut custom = CustomPalettes::default();
    let mut opened = Vec::new();
    custom.register(
        &key,
        Some(&rules),
        Some(rules.art()),
        "sno",
        true,
        &mut |file| {
            opened.push(file.to_owned());
            true
        },
    );
    assert_eq!(opened, ["axessno.pal"]);
    let empty = HashSet::new();
    assert_eq!(
        sprite_palette_for_key(&key, Some(rules.art()), &empty, &empty, None, &custom, true),
        SpritePaletteChoice::AresCustom,
        "Phobos 0x4236F0 substitutes a loaded CustomPalette for Tiled"
    );
    assert_eq!(
        sprite_palette_for_key(
            &key,
            Some(rules.art()),
            &empty,
            &empty,
            None,
            &custom,
            false
        ),
        SpritePaletteChoice::Anim,
        "stock Tiled keeps ANIM.PAL when Phobos is off"
    );

    // 0x4236F0 has no IsVeins guard (unlike Ares' 0x4232CE), so a Tiled
    // IsVeins anim also reaches its loaded CustomPalette.
    let veins = tiled_anim_key("VEINS", 0);
    custom.register(
        &veins,
        Some(&rules),
        Some(rules.art()),
        "sno",
        true,
        &mut |file| {
            opened.push(file.to_owned());
            true
        },
    );
    assert_eq!(opened, ["axessno.pal", "axessno.pal"]);
    assert_eq!(
        sprite_palette_for_key(
            &veins,
            Some(rules.art()),
            &empty,
            &empty,
            None,
            &custom,
            true
        ),
        SpritePaletteChoice::AresCustom
    );

    let plain_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimPalette,
        type_id: "PLAIN".into(),
        facing: 0,
        frame: 0,
        house_color: crate::rules::house_colors::NO_REMAP,
    };
    custom.register(
        &plain_key,
        Some(&rules),
        Some(rules.art()),
        "sno",
        true,
        &mut |_| true,
    );
    assert_eq!(
        sprite_palette_for_key(
            &plain_key,
            Some(rules.art()),
            &empty,
            &empty,
            None,
            &custom,
            true
        ),
        SpritePaletteChoice::Anim,
        "only Tiled's AnimPalette hook uses CustomPalette; frozen ANIM.PAL does not"
    );

    // A custom palette that fails to load keeps the stock ANIM.PAL convert.
    let mut failed = CustomPalettes::default();
    failed.register(
        &key,
        Some(&rules),
        Some(rules.art()),
        "sno",
        true,
        &mut |_| false,
    );
    assert_eq!(
        sprite_palette_for_key(&key, Some(rules.art()), &empty, &empty, None, &failed, true),
        SpritePaletteChoice::Anim
    );

    // Phobos off skips registration and keeps the stock ANIM.PAL path.
    let mut stock = CustomPalettes::default();
    stock.register(
        &key,
        Some(&rules),
        Some(rules.art()),
        "sno",
        false,
        &mut |_| panic!("Phobos-off Tiled must not load CustomPalette"),
    );
    assert_eq!(
        sprite_palette_for_key(&key, Some(rules.art()), &empty, &empty, None, &stock, false),
        SpritePaletteChoice::Anim
    );
}

#[test]
fn bullet_palette_context_ignores_animation_aliases_and_alt_palette() {
    let rules = simple_rules("[120MM]\nImage=REDIRECT\nAltPalette=yes\n");
    let mut projectile = rules.projectile("Cannon").unwrap().clone();
    let art = rules.art();
    let effects = HashSet::from(["CANNON".to_string()]);
    let cells = effects.clone();
    for (anim, firer, expected) in [
        (false, false, SpritePaletteChoice::Bullet),
        (true, false, SpritePaletteChoice::Anim),
        (false, true, SpritePaletteChoice::Unit),
        (true, true, SpritePaletteChoice::Anim),
    ] {
        projectile.anim_palette = anim;
        projectile.firers_palette = firer;
        let key = projectile_key("Cannon", &projectile, 0, HouseColorIndex(4));
        assert_eq!(
            sprite_palette_for_key(
                &key,
                Some(art),
                &effects,
                &cells,
                None,
                &CustomPalettes::default(),
                false,
            ),
            expected
        );
        assert_eq!(
            key.house_color,
            if firer && !anim {
                HouseColorIndex(4)
            } else {
                HouseColorIndex(0)
            }
        );
    }
    let candidates = projectile_shp_candidates(&projectile, "tem", "TEMPERATE");
    let corpus = native();
    let loads = &corpus["controls"]["rows"][2]["first"]["asset_loads"];
    assert_eq!(candidates[0], loads[0]["name"].as_str().unwrap());
}

#[test]
fn projectile_theater_candidates_match_original_image_loader() {
    let corpus = native();
    let theaters = [
        ("tem", "TEMPERATE"),
        ("sno", "SNOW"),
        ("urb", "URBAN"),
        ("des", "DESERT"),
        ("ubn", "NEWURBAN"),
        ("lun", "LUNAR"),
    ];
    for row in corpus["controls"]["filenames"].as_array().unwrap() {
        let (ext, theater) = theaters[row["theater"].as_u64().unwrap() as usize];
        let rules = rules(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nPrimary=105mm\n[105mm]\nProjectile=Cannon\n[Cannon]\nImage=GTTEST\n",
            &format!("[GTTEST]\n{}=yes\n", row["key"].as_str().unwrap()),
        );
        let candidates =
            projectile_shp_candidates(rules.projectile("Cannon").unwrap(), ext, theater);
        let expected: Vec<_> = row["loads"].as_array().unwrap()[..2]
            .iter()
            .map(|v| v["name"].as_str().unwrap().to_ascii_uppercase())
            .collect();
        assert_eq!(
            candidates
                .iter()
                .map(|s| s.to_ascii_uppercase())
                .collect::<Vec<_>>(),
            expected,
            "{theater} {}",
            row["key"]
        );
    }
}

#[test]
fn bullet_frame_lookup_preserves_native_stencil_and_rejects_out_of_range() {
    let corpus = native();
    let hex = corpus["physical_image"]["hex"].as_str().unwrap();
    let bytes: Vec<_> = hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect();
    let source = ShpSource::decode(
        std::sync::Arc::<[u8]>::from(bytes.as_slice()).into(),
        "120MM.SHP".to_string(),
        (0, 0),
    )
    .unwrap();
    let rules = simple_rules("");
    let projectile = rules.projectile("Cannon").unwrap();
    let key = projectile_key("Cannon", projectile, 0, HouseColorIndex(0));
    let mut raw = [0; 768];
    for c in corpus["palettes"][0]["colors"].as_array().unwrap() {
        let i = c["index"].as_u64().unwrap() as usize;
        for k in 0..3 {
            raw[i * 3 + k] = c["raw6"][k].as_u64().unwrap() as u8;
        }
    }
    let palette = Palette::from_bytes(&raw).unwrap();
    let rendered = render_shp_key(
        &source,
        &palette,
        false,
        &key,
        Some(&rules),
        &mut ShpPalettes::default(),
    )
    .unwrap();
    assert_eq!(rendered.frame, 0);
    assert_eq!([rendered.width, rendered.height], [4, 4]);
    assert_eq!([rendered.offset_x, rendered.offset_y], [-2.0, -2.0]);
    assert_eq!(rendered.canvas_rect, [-12.0, -12.0, 24.0, 24.0]);
    assert!(
        render_shp_key(
            &source,
            &palette,
            false,
            &projectile_key("Cannon", projectile, 1, HouseColorIndex(0)),
            Some(&rules),
            &mut ShpPalettes::default(),
        )
        .is_none()
    );
}

#[test]
fn firer_registration_covers_each_house_scheme_and_lookup_uses_the_supplied_one() {
    let rules = rules(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nPrimary=105mm\n[105mm]\nProjectile=Cannon\n[Cannon]\nImage=120MM\nFirersPalette=yes\n",
        "",
    );
    let projectile = rules.projectile("Cannon").unwrap();
    let assets = AssetManager::from_loose_root_for_test(&std::env::temp_dir());
    // Already bound two-frame asset. The draw selects the retained Bullet+114
    // House's scheme or the local player's (`0x004683A1..0x004683D1`), so
    // every House colour of the match is registered, and no ANIM.PAL key.
    let mut files = HashMap::from([("CANNON".to_string(), ("120MM.SHP".to_string(), 2))]);
    let house_colors = HouseColorMap::from([
        ("Russians".to_string(), HouseColorIndex(4)),
        ("Americans".to_string(), HouseColorIndex(2)),
        ("Neutral".to_string(), crate::rules::house_colors::NO_REMAP),
    ]);
    let mut needed = HashSet::new();
    register_projectile_frames(
        &mut needed,
        &mut files,
        &assets,
        Some(&rules),
        &house_colors,
        "tem",
        "TEMPERATE",
        None,
    );
    let expected: HashSet<_> = (0..2)
        .flat_map(|frame| {
            house_colors
                .values()
                .map(move |&color| projectile_key("Cannon", projectile, frame, color))
        })
        .collect();
    assert_eq!(needed, expected);
    assert!(
        needed
            .iter()
            .all(|key| key.palette_context == ShpPaletteContext::BulletFirer)
    );
    let entry = |page| ShpSpriteEntry {
        custom_palette: false,
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [4.0; 2],
        offset_x: -2.0,
        offset_y: -2.0,
        canvas_rect: [-12.0, -12.0, 24.0, 24.0],
        extended: false,
        page,
        source_palette: 1,
    };
    for frame in 0..2 {
        let russian = projectile_key("Cannon", projectile, frame, HouseColorIndex(4));
        let american = projectile_key("Cannon", projectile, frame, HouseColorIndex(2));
        let atlas = SpriteAtlas::new(
            Vec::new(),
            HashMap::from([(russian, entry(0)), (american, entry(1))]),
            ShpPalettes::default(),
        );
        for (scheme, page) in [(HouseColorIndex(4), 0), (HouseColorIndex(2), 1)] {
            assert_eq!(
                atlas
                    .projectile_sprite("Cannon", projectile, frame, scheme)
                    .unwrap()
                    .page,
                page
            );
        }
        assert!(
            atlas
                .projectile_sprite("Cannon", projectile, 2, HouseColorIndex(4))
                .is_none()
        );
    }
}
#[test]
#[ignore = "requires physical retail archives; production selected Hills reader and SHP/palette binding"]
fn retail_hills_projectile_assets_match_original_reader_and_physical_bytes() {
    let root = std::env::var("RA2_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| crate::test_fixture::game_config().unwrap().paths.ra2_dir);
    let scenario = crate::headless_scenario::load(&root, "Hills.mmx", 0x0B21_D6E5).unwrap();
    let rules = &scenario.runtime.resources.rules;
    let art = rules.art();
    let assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let corpus = native();
    let projectile = rules.projectile("Cannon").unwrap();
    assert_eq!(rules.object("MTNK").unwrap().primary(), Some("105mm"));
    assert_eq!(
        rules.weapon("105mm").unwrap().projectile.as_deref(),
        Some("Cannon")
    );
    let mut needed = HashSet::new();
    let mut files = HashMap::new();
    register_projectile_frames(
        &mut needed,
        &mut files,
        &assets,
        Some(rules),
        &HouseColorMap::new(),
        "tem",
        "TEMPERATE",
        None,
    );
    let (file, count) = &files["CANNON"];
    assert_eq!(
        u64::from(*count),
        corpus["layers"][0]["state"]["frame_count"]
            .as_u64()
            .unwrap()
    );
    assert!(needed.contains(&projectile_key("Cannon", projectile, 0, HouseColorIndex(0))));
    let data = assets.get_ref(file).unwrap();
    assert_eq!(
        data.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        corpus["physical_image"]["hex"].as_str().unwrap()
    );
    let mut source = load_shp_source(
        &assets,
        "CANNON",
        Some(file),
        "tem",
        "TEMPERATE",
        Some(rules),
        Some(art),
        ShpImageKind::Object,
    )
    .unwrap();
    source.draw_offsets = (0, 0);
    let palette = Palette::from_bytes(assets.get_ref("palette.pal").unwrap()).unwrap();
    let mut palettes = ShpPalettes::default();
    let sprite = render_shp_key(
        &source,
        &palette,
        false,
        &projectile_key("Cannon", projectile, 0, HouseColorIndex(0)),
        Some(rules),
        &mut palettes,
    )
    .unwrap();
    assert_eq!(sprite.frame, 0);
    let sprite_rgba = palettes.rgba(&sprite);
    for (index, rgba) in sprite.indices().iter().zip(sprite_rgba.as_chunks::<4>().0) {
        let c = corpus["palettes"][0]["colors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["index"].as_u64() == Some(u64::from(*index)))
            .unwrap();
        assert_eq!(
            &rgba[..3],
            &std::array::from_fn::<_, 3, _>(|k| c["raw6"][k].as_u64().unwrap() as u8 * 4)
        );
        assert_eq!(rgba[3], if *index == 0 { 0 } else { 255 });
    }
}

/// Only pinned physical bytes are installed; no implementation-generated SHP.
struct ProjectileAssetDirectory(std::path::PathBuf);

impl ProjectileAssetDirectory {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vera20k-projectile-image-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for ProjectileAssetDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn projectile_asset_binding_uses_native_last_load_not_current_image_text() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/bridge_render_art_state.json",
    ))
    .unwrap();
    let bytes = native()["physical_image"]["hex"]
        .as_str()
        .unwrap()
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect::<Vec<_>>();
    let directory = ProjectileAssetDirectory::new();
    std::fs::write(directory.0.join("120mm.shp"), bytes).unwrap();
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    for case in corpus["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case["name"].as_str().unwrap().starts_with("physical_"))
    {
        let id = case["identity"].as_str().unwrap();
        let prefix = format!(
            "[General]\nMetallicDebris=D\n[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile={id}\n"
        );
        let art = IniFile::from_str(case["art"].as_str().unwrap());
        let mut layers = RulesLayerStack::new(IniFile::from_str(&prefix));
        let initial =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        let unread = initial.projectile(id).unwrap();
        assert_eq!(
            unread.image.as_deref(),
            case["constructor"]["image"].as_str()
        );
        assert!(
            projectile_shp_candidates(unread, "tem", "TEMPERATE").is_empty(),
            "constructor text is not an admitted image load"
        );
        for row in case["rows"].as_array().unwrap() {
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str(row["rules"].as_str().unwrap()),
            );
            let rules =
                RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap())
                    .unwrap();
            let projectile = rules.projectile(id).unwrap();
            let candidates = projectile_shp_candidates(projectile, "tem", "TEMPERATE");
            let found = find_shp(&assets, &candidates);
            assert_eq!(
                found.as_ref().map(|(name, _)| *name),
                row["state"]["loaded_file"].as_str(),
                "{} {}",
                case["name"],
                row["rules"]
            );
            let count = found.as_ref().map_or(0, |(_, bytes)| {
                ShpFile::frame_count_from_bytes(bytes).unwrap()
            });
            assert_eq!(
                u64::from(count),
                row["state"]["frame_count"].as_u64().unwrap()
            );
            if let Some((_, bytes)) = found {
                let shp = ShpFile::from_bytes(&bytes).unwrap();
                assert_eq!(
                    serde_json::json!([shp.width, shp.height]),
                    row["state"]["canvas"]
                );
            }
            let mut needed = HashSet::new();
            let mut files = HashMap::new();
            register_projectile_frames(
                &mut needed,
                &mut files,
                &assets,
                Some(&rules),
                &HouseColorMap::new(),
                "tem",
                "TEMPERATE",
                None,
            );
            assert_eq!(
                needed.len(),
                if projectile.inviso {
                    0
                } else {
                    usize::from(count)
                }
            );
        }
    }
}
