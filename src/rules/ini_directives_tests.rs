//! Regression scenarios adapted from mono's IniDirectiveTests, plus VERA's
//! native parser, source-selection and snapshot boundaries.
use super::*;

fn text(ini: &IniFile, section: &str, key: &str) -> Option<String> {
    ini.section(section)?
        .read_name(key, usize::MAX)
        .map(str::to_owned)
}

fn expand(root: &str, files: &[(&str, &str)]) -> ExpandedIni {
    process_directives(
        IniFile::from_str(root),
        "root.ini",
        |name| {
            Ok(files
                .iter()
                .find(|(key, _)| *key == name)
                .filter(|(_, body)| !body.is_empty())
                .map(|(_, body)| body.as_bytes().to_vec()))
        },
        DirectiveOptions::default(),
    )
    .unwrap()
}

#[test]
fn ini_directives_phobos_missing_file_is_fatal_even_when_not_strict() {
    // Phobos CCINIClass_Load_Inheritance calls Debug::FatalErrorAndExit for a
    // listed file that does not exist; Ares only skips it.
    let error = process_directives(
        IniFile::from_str("[$Include]\n0=missing.ini\n"),
        "root.ini",
        |_| Ok(None),
        DirectiveOptions::default(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, DiagnosticKind::IncludeMissing);
    assert_eq!(error.reference_chain, ["root.ini", "missing.ini"]);
}

#[test]
fn ini_directives_inheritance_depth_cuts_only_unresolved_branch() {
    let root = "[Child]\n$Inherits=Parent\nOwn=yes\n[Parent]\n$Inherits=Base\nParentValue=yes\n[Base]\nDeep=yes\n";
    let result = process_directives(
        IniFile::from_str(root),
        "root.ini",
        |_| panic!("no include"),
        DirectiveOptions {
            max_depth: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(
        result.diagnostics[0].reference_chain,
        ["Child", "Parent", "Base"]
    );
    assert_eq!(
        result.diagnostics[0].kind,
        DiagnosticKind::InheritanceDepthLimit
    );
    assert!(text(&result.ini, "Child", "ParentValue").is_none());
    assert_eq!(text(&result.ini, "Child", "Own").as_deref(), Some("yes"));
}

#[test]
fn ini_directives_no_directive_preserves_native_duplicates_hash_and_saved_bytes() {
    let root = IniFile::from_str("[Unit]\nValue=first\nValue=ignored\n[Unit]\nOther=secondbody\n");
    let bytes = crate::util::save_codec::serialize(&root).unwrap();
    let hash = root.content_hash();
    let result = process_directives(
        root,
        "root.ini",
        |_| panic!("no file IO"),
        Default::default(),
    )
    .unwrap();
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.ini.content_hash(), hash);
    assert_eq!(
        crate::util::save_codec::serialize(&result.ini).unwrap(),
        bytes
    );
}

#[test]
fn ini_directives_reject_zero_depth_even_without_directives() {
    let result = process_directives(
        IniFile::empty(),
        "root.ini",
        |_| Ok(None),
        DirectiveOptions {
            max_depth: 0,
            ..Default::default()
        },
    );
    assert_eq!(result.err().unwrap().kind, DiagnosticKind::InvalidDepth);
}

#[test]
fn ini_directives_raw_parse_and_restore_never_open_files_or_expand_again() {
    let raw = IniFile::from_str("[#include]\n0=child.ini\n[Child]\n$Inherits=Base\n");
    assert!(raw.section("Base").is_none());
    let bytes = crate::util::save_codec::serialize(&raw).unwrap();
    let restored: IniFile = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(restored.content_hash(), raw.content_hash());
    assert!(restored.section("Base").is_none());
}

#[test]
fn ini_directives_inheritance_rejects_high_fan_out_before_copying() {
    // One parent, every child at depth one and acyclic: neither the depth nor
    // the cycle limit can bound this repeated copy, so only the aggregate
    // expanded-text budget can. Values stay under the 511-byte physical line
    // limit so the parser stores them whole.
    let value = "v".repeat(256);
    let keys: Vec<String> = (0..256).map(|index| format!("Key{index:03}")).collect();
    let per_child: usize = keys.iter().map(|key| key.len() + value.len()).sum();
    let parent: String = keys.iter().map(|key| format!("{key}={value}\n")).collect();
    let section = |index: usize| format!("[Child{index}]\n$Inherits=Base\n");
    // Children that fit in the budget this document's own text licenses.
    let budget = inherited_text_budget(&IniFile::from_str(&format!(
        "[Base]\n{parent}{}",
        section(0)
    )));
    let children = budget / per_child;
    assert!(children > 1, "the fixture must allow a wide fan-out");
    let mut root = format!("[Base]\n{parent}");
    for index in 0..children {
        root.push_str(&section(index));
    }
    let within = expand(&root, &[]);
    assert!(within.diagnostics.is_empty());
    for index in [0, children - 1] {
        assert_eq!(
            text(&within.ini, &format!("Child{index}"), &keys[255]).as_deref(),
            Some(value.as_str())
        );
    }
    // One more copy of the same parent crosses it.
    root.push_str(&section(children));
    let error = process_directives(
        IniFile::from_str(&root),
        "root.ini",
        |_| panic!("no include"),
        DirectiveOptions::default(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, DiagnosticKind::InheritanceWorkLimit);
    assert_eq!(error.reference_chain, [format!("Child{children}")]);
}

#[test]
fn ini_directives_inheritance_fan_out_within_budget_copies_missing_keys() {
    // Charging is per copied entry, not per parent visit: 32 children reuse one
    // completed parent, each keeps its own authored `Own`, and each still
    // receives the remaining keys.
    let mut root = String::from("[Base]\nShared=a\nExtra=b\n");
    for index in 0..32 {
        root.push_str(&format!("[Child{index}]\n$Inherits=Base\nOwn={index}\n"));
    }
    let result = expand(&root, &[]);
    assert!(result.diagnostics.is_empty());
    for index in [0, 31] {
        let name = format!("Child{index}");
        let own = index.to_string();
        assert_eq!(text(&result.ini, &name, "Shared").as_deref(), Some("a"));
        assert_eq!(text(&result.ini, &name, "Extra").as_deref(), Some("b"));
        assert_eq!(
            text(&result.ini, &name, "Own").as_deref(),
            Some(own.as_str())
        );
    }
}

#[test]
fn ini_directives_inherit_from_a_section_below_and_inside_an_included_file() {
    // A parent may sit anywhere in the composed document, not only above the
    // child, and an included file's own `$Inherits` expands too.
    let expanded = expand(
        "[$Include]\n0=child.ini\n[Child]\n$Inherits=Base\n",
        &[("child.ini", "[Base]\nValue=base\n")],
    );
    assert!(expanded.diagnostics.is_empty());
    assert_eq!(
        text(&expanded.ini, "Child", "Value").as_deref(),
        Some("base")
    );
    let below = expand("[Child]\n$Inherits=Base\n[Base]\nValue=base\n", &[]);
    assert_eq!(text(&below.ini, "Child", "Value").as_deref(), Some("base"));
}

#[test]
fn ini_directives_inheritance_prefers_the_left_parent() {
    // `$Inherits=Left,Right`: a key both parents hold comes from the left one,
    // and the right parent still supplies the keys only it holds.
    let expanded = expand(
        "[Child]\n$Inherits=Left,Right\n\
         [Left]\nValue=left\n\
         [Right]\nValue=right\nOnly=right\n",
        &[],
    );
    assert!(expanded.diagnostics.is_empty());
    assert_eq!(
        text(&expanded.ini, "Child", "Value").as_deref(),
        Some("left")
    );
    assert_eq!(
        text(&expanded.ini, "Child", "Only").as_deref(),
        Some("right")
    );
}

#[test]
fn ini_directives_inheritance_resolves_parents_like_the_native_crc() {
    // Phobos reads a parent through the CRC lookup, which ignores case; the
    // compatibility projection's exact map must behave the same. Empty list
    // items are not sections and produce no diagnostic.
    let expanded = expand("[Child]\n$Inherits=,base,\n[Base]\nValue=base\n", &[]);
    assert!(expanded.diagnostics.is_empty());
    assert_eq!(
        text(&expanded.ini, "Child", "Value").as_deref(),
        Some("base")
    );
}

#[test]
fn ini_directives_probe_vfs_sources_and_immutable_consumed_snapshots() {
    use crate::rules::retail_sources::select_ini_with_options;
    use crate::test_fixture::TestDirectory;
    let dir = TestDirectory::new("ini-directives-source");
    dir.write(
        "root.ini",
        b"[#include]\n0=./CHILD.INI\n[Child]\n$Inherits=Base\nOwn=root\n",
    );
    dir.write("child.ini", b"[Base]\nOwn=base\nOther=child\n");
    let assets = crate::assets::asset_manager::AssetManager::from_loose_root_for_test(dir.path());
    let selected = select_ini_with_options(&assets, "root.ini", Default::default()).unwrap();
    assert!(selected.directive_diagnostics.is_empty());
    assert_eq!(selected.included_sources.len(), 1);
    assert!(
        selected.included_sources[0]
            .source_archive
            .starts_with("loose:")
    );
    assert_eq!(text(&selected.ini, "Child", "Own").as_deref(), Some("root"));
    assert_eq!(
        text(&selected.ini, "Child", "Other").as_deref(),
        Some("child")
    );
    dir.write("child.ini", b"[Base]\nOther=changed\n");
    assert_eq!(
        text(&selected.ini, "Child", "Other").as_deref(),
        Some("child")
    );
}

#[test]
fn ini_directives_production_child_changes_effective_hash_and_survives_restore() {
    let a = expand(
        "[#include]\n0=child.ini\n",
        &[("child.ini", "[Unit]\nValue=a\n")],
    );
    let b = expand(
        "[#include]\n0=child.ini\n",
        &[("child.ini", "[Unit]\nValue=b\n")],
    );
    assert_ne!(a.ini.content_hash(), b.ini.content_hash());
    let saved = crate::util::save_codec::serialize(&a.ini).unwrap();
    let restored: IniFile = crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(text(&restored, "Unit", "Value").as_deref(), Some("a"));
    assert_eq!(a.ini.content_hash(), restored.content_hash());
}

/// The directives' switch is the document's own data, not the build's Phobos
/// capability, so this scenario must hold in a `phobos` capability build too.
#[test]
fn ini_directives_every_build_expands_phobos_data_without_the_capability() {
    use crate::rules::retail_sources::select_ini;
    use crate::test_fixture::TestDirectory;

    let dir = TestDirectory::new("ini-directives-every-build");
    dir.write(
        "root.ini",
        b"[$Include]\n0=child.ini\n\
          [Child]\nOwn=root\n$Inherits=Base\n\
          [Base]\nInherited=parent\n",
    );
    dir.write("child.ini", b"[Included]\nValue=child\n");
    // A loose game ships no `ares.mix`, so it reads the stock way; the
    // document's `[$Include]` and `$Inherits=` still expand.
    let assets = crate::assets::asset_manager::AssetManager::from_loose_root_for_test(dir.path());
    let selected = select_ini(&assets, "root.ini").expect("directive root");
    assert!(selected.directive_diagnostics.is_empty());
    assert_eq!(selected.included_sources.len(), 1);
    // `[$Include]` merged the child, and `$Inherits=` copied the parent into
    // the child in the same read.
    assert_eq!(
        text(&selected.ini, "Included", "Value").as_deref(),
        Some("child")
    );
    assert_eq!(
        text(&selected.ini, "Child", "Inherited").as_deref(),
        Some("parent")
    );
    assert_eq!(text(&selected.ini, "Child", "Own").as_deref(), Some("root"));
}

#[test]
fn ini_directives_every_build_leaves_a_plain_document_unchanged() {
    use crate::rules::ares_switch::read_ares_way;
    use crate::rules::retail_sources::select_ini;
    use crate::test_fixture::TestDirectory;

    let root = "[Unit]\nValue=1\n[Unit]\nValue=2\n";
    let dir = TestDirectory::new("ini-directives-plain");
    dir.write("root.ini", root.as_bytes());
    let assets = crate::assets::asset_manager::AssetManager::from_loose_root_for_test(dir.path());
    let selected = select_ini(&assets, "root.ini").expect("plain root");
    assert!(selected.directive_diagnostics.is_empty());
    assert!(selected.included_sources.is_empty());
    let _ares = read_ares_way(false);
    assert_eq!(
        selected.ini.content_hash(),
        IniFile::from_str(root).content_hash()
    );
}

#[test]
fn directive_diagnostic_display_omits_variant_and_redundant_chain() {
    let direct = DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeMissing,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec![
            "rulesmd.ini".into(),
            "rules_minimap_terrain_colors.ini".into(),
        ],
        message: "Included file 'rules_minimap_terrain_colors.ini' is missing".into(),
    };
    assert_eq!(
        direct.to_string(),
        "rulesmd.ini: Included file 'rules_minimap_terrain_colors.ini' is missing"
    );

    let nested = DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeMissing,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec!["rulesmd.ini".into(), "a.ini".into(), "b.ini".into()],
        message: "Included file 'b.ini' is missing".into(),
    };
    assert_eq!(
        nested.to_string(),
        "rulesmd.ini: Included file 'b.ini' is missing (rulesmd.ini -> a.ini -> b.ini)"
    );

    let root_only = DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeWorkLimit,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec!["rulesmd.ini".into()],
        message: "Maximum total include references 16 exceeded".into(),
    };
    assert_eq!(
        root_only.to_string(),
        "rulesmd.ini: Maximum total include references 16 exceeded"
    );

    let load_failed = DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeLoadFailed,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec!["rulesmd.ini".into(), "extra.ini".into()],
        message: "Unable to load 'extra.ini': permission denied".into(),
    };
    assert_eq!(
        load_failed.to_string(),
        "rulesmd.ini: Unable to load 'extra.ini': permission denied"
    );

    let substring_cycle = DirectiveDiagnostic {
        kind: DiagnosticKind::IncludeCycle,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec!["rulesmd.ini".into(), "skip".into()],
        message: "Circular reference skipped".into(),
    };
    assert_eq!(
        substring_cycle.to_string(),
        "rulesmd.ini: Circular reference skipped (rulesmd.ini -> skip)"
    );

    let missing_parent = DirectiveDiagnostic {
        kind: DiagnosticKind::InheritanceParentMissing,
        source_name: "rulesmd.ini".into(),
        reference_chain: vec!["Child".into(), "Parent".into()],
        message: "Parent section 'Parent' is missing".into(),
    };
    assert_eq!(
        missing_parent.to_string(),
        "rulesmd.ini: Parent section 'Parent' is missing (Child -> Parent)"
    );
}
