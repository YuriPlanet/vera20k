use super::github::{pick_legacy_launcher_asset, GitHubAssetDoc};
use base64::Engine;
use super::*;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

fn make_keypair() -> (Ed25519KeyPair, String) {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());
    (kp, pub_b64)
}

fn sign_b64(kp: &Ed25519KeyPair, bytes: &[u8]) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .encode(kp.sign(bytes).as_ref())
        .into_bytes()
}

#[test]
fn parse_semver_handles_tags_build_suffixes_and_ordering() {
    assert_eq!(
        SemVer::parse("0.4.6"),
        Some(SemVer {
            major: 0,
            minor: 4,
            patch: 6
        })
    );
    assert_eq!(SemVer::parse("v0.4.7"), SemVer::parse("0.4.7"));
    assert_eq!(
        SemVer::parse("0.4.6:d0e3bb8b1d03d440"),
        SemVer::parse("0.4.6")
    );
    assert_eq!(SemVer::parse("v1.2.3-20261205"), SemVer::parse("1.2.3"));
    assert_eq!(SemVer::parse_strict("v1.2.3"), None);
    assert_eq!(SemVer::parse_strict("1.2.3-20261205"), None);
    assert_eq!(
        SemVer::parse_strict("1.2.3"),
        Some(SemVer {
            major: 1,
            minor: 2,
            patch: 3
        })
    );
    assert!(SemVer::parse("0.4.7").unwrap() > SemVer::parse("0.4.6").unwrap());
    assert!(SemVer::parse("0.10.0").unwrap() > SemVer::parse("0.4.9").unwrap());
    assert_eq!(SemVer::parse("01.2.3"), None);
    assert_eq!(SemVer::parse("not-a-version"), None);
}

#[test]
fn verify_engine_and_launcher_manifest_accepts_ed25519_and_rejects_tampering() {
    let (kp, pub_b64) = make_keypair();
    let sha = "a".repeat(64);
    let lsha = "b".repeat(64);
    let manifest = format!(
        r#"{{
          "version": "0.4.9",
          "tag": "v0.4.9",
          "updater": 1,
          "update_key": "{pub_b64}",
          "notes": ["Improved AI harvesting.", "Fixed replay desync."],
          "files": {{
            "macos": {{
              "key": "releases/v0.4.9/vera20k-0.4.9-macos-arm64.dmg",
              "name": "vera20k-0.4.9-macos-arm64.dmg",
              "sha256": "{sha}",
              "size": 52000000
            }},
            "linux-arm64": {{
              "key": "releases/v0.4.9/vera20k-0.4.9-linux-arm64.AppImage",
              "name": "vera20k-0.4.9-linux-arm64.AppImage",
              "sha256": "{sha}",
              "size": 49000000
            }}
          }},
          "launcher_files": {{
            "windows": {{
              "key": "releases/v0.4.9/vera20k-launcher-0.4.9-windows-x64-setup.exe",
              "name": "vera20k-launcher-0.4.9-windows-x64-setup.exe",
              "sha256": "{lsha}",
              "size": 14000000
            }},
            "macos": {{
              "key": "releases/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg",
              "name": "vera20k-launcher-0.4.9-macos-universal.dmg",
              "sha256": "{lsha}",
              "size": 24000000
            }},
            "linux": {{
              "key": "releases/v0.4.9/vera20k-launcher-0.4.9-linux-x64.deb",
              "name": "vera20k-launcher-0.4.9-linux-x64.deb",
              "sha256": "{lsha}",
              "size": 12000000
            }}
          }}
        }}"#
    );
    let sig = sign_b64(&kp, manifest.as_bytes());
    for platform in ["macos", "linux-arm64"] {
        let offer = verify_engine_manifest(manifest.as_bytes(), &sig, &pub_b64, platform)
            .expect("valid signed manifest should verify");
        assert!(matches!(offer, ManifestOffer::Verified(_)));
    }

    // Both Apple Silicon (`macos`) and Intel (`macos-x64`) resolve the universal launcher DMG.
    for (platform, expected_name) in [
        ("windows", "vera20k-launcher-0.4.9-windows-x64-setup.exe"),
        ("macos", "vera20k-launcher-0.4.9-macos-universal.dmg"),
        ("macos-x64", "vera20k-launcher-0.4.9-macos-universal.dmg"),
        ("linux", "vera20k-launcher-0.4.9-linux-x64.deb"),
    ] {
        let offer = verify_launcher_manifest(manifest.as_bytes(), &sig, &pub_b64, platform)
            .expect("valid launcher manifest")
            .expect("launcher_files present");
        match offer {
            ManifestOffer::Verified(rel) => {
                assert_eq!(rel.version, SemVer::parse("0.4.9").unwrap());
                assert_eq!(rel.name, expected_name);
                assert_eq!(rel.sha256, lsha);
            }
            other => panic!("expected Verified launcher offer, got {other:?}"),
        }
    }

    // ARM64 Linux has no `.deb` yet, so it degrades cleanly to Manual with notes.
    assert!(matches!(
        verify_launcher_manifest(manifest.as_bytes(), &sig, &pub_b64, "linux-arm64"),
        Ok(Some(ManifestOffer::Manual { .. }))
    ));

    // Manifests before v0.4.9 lack `launcher_files` and return Ok(None) for GitHub fallback.
    let legacy_manifest = format!(
        r#"{{"version":"0.4.8","tag":"v0.4.8","updater":1,"update_key":"{pub_b64}","files":{{}}}}"#
    );
    let legacy_sig = sign_b64(&kp, legacy_manifest.as_bytes());
    assert_eq!(
        verify_launcher_manifest(legacy_manifest.as_bytes(), &legacy_sig, &pub_b64, "macos")
            .unwrap(),
        None
    );

    // Tampered manifest fails signature check
    let tampered = manifest.replace("24000000", "24000001");
    assert!(verify_launcher_manifest(tampered.as_bytes(), &sig, &pub_b64, "macos").is_err());

    // Path traversal key signed even by valid key is rejected
    let bad_key_manifest = manifest.replace(
        "releases/v0.4.9/vera20k-0.4.9-macos-arm64.dmg",
        "releases/v0.4.9/../evil.dmg",
    );
    let bad_sig = sign_b64(&kp, bad_key_manifest.as_bytes());
    assert!(
        verify_engine_manifest(bad_key_manifest.as_bytes(), &bad_sig, &pub_b64, "macos")
            .is_err()
    );
}

#[test]
fn verify_engine_manifest_returns_new_key_when_signed_by_rotated_key() {
    let (_old_kp, old_pub_b64) = make_keypair();
    let (new_kp, new_pub_b64) = make_keypair();
    let manifest = format!(
        r#"{{
          "version": "0.5.0",
          "tag": "v0.5.0",
          "updater": 1,
          "update_key": "{new_pub_b64}",
          "notes": ["Key rotation test"],
          "files": {{}}
        }}"#
    );
    let sig = sign_b64(&new_kp, manifest.as_bytes());
    let offer = verify_engine_manifest(manifest.as_bytes(), &sig, &old_pub_b64, "macos")
        .expect("rotated key manifest should return NewKey");
    assert_eq!(
        offer,
        ManifestOffer::NewKey {
            version: SemVer::parse("0.5.0").unwrap(),
            tag: "v0.5.0".to_string(),
        }
    );
}

#[test]
fn parse_github_release_matches_unified_v_tags_and_ignores_engine_only_releases() {
    let sha = "c".repeat(64);
    let payload = serde_json::json!([
        {
            "tag_name": "v0.4.10-20261211-120000",
            "prerelease": true,
            "assets": [
                {
                    "name": "vera20k-launcher-0.4.10-macos-universal-20261211-120000-abcdef0.dmg",
                    "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.10-20261211-120000/x.dmg"
                }
            ]
        },
        {
            "tag_name": "v0.4.9",
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.9",
            "published_at": "2026-12-11T12:00:00Z",
            "body": "### Changes since v0.4.8\n\n- Unified desktop launcher release.\n- [All changes](https://github.com/YuriPlanet/vera20k/compare/v0.4.8...v0.4.9)\n",
            "assets": [
                {"name": "vera20k-0.4.9-windows-x64-setup.exe", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-windows-x64-setup.exe"},
                {"name": "vera20k-0.4.9-macos-arm64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-macos-arm64.dmg"},
                {"name": "vera20k-0.4.9-macos-x64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-macos-x64.dmg"},
                {"name": "vera20k-0.4.9-linux-x64.AppImage", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-0.4.9-linux-x64.AppImage"},
                {"name": "vera20k-launcher-0.4.9-windows-x64-setup.exe", "size": 14123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-windows-x64-setup.exe"},
                {"name": "vera20k-launcher-0.4.9-macos-universal.dmg", "size": 24123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg"},
                {"name": "vera20k-launcher-0.4.9-linux-x64.deb", "size": 12123456, "digest": format!("sha256:{sha}"), "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-linux-x64.deb"}
            ]
        },
        {
            "tag_name": "v0.4.8",
            "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8",
            "assets": [
                {"name": "vera20k-0.4.8-macos-arm64.dmg", "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"}
            ]
        }
    ]);
    let json_bytes = serde_json::to_vec(&payload).unwrap();

    for (platform, expected) in [
        ("windows", "vera20k-launcher-0.4.9-windows-x64-setup.exe"),
        ("macos", "vera20k-launcher-0.4.9-macos-universal.dmg"),
        ("macos-x64", "vera20k-launcher-0.4.9-macos-universal.dmg"),
        ("linux", "vera20k-launcher-0.4.9-linux-x64.deb"),
    ] {
        let info = parse_github_launcher_release(&json_bytes, "0.4.8", platform).unwrap();
        assert!(info.update_available);
        assert_eq!(info.latest_version.as_deref(), Some("0.4.9"));
        assert_eq!(info.latest_tag.as_deref(), Some("v0.4.9"));
        assert_eq!(info.asset_name.as_deref(), Some(expected));
        assert_eq!(info.installer_sha256.as_deref(), Some(sha.as_str()));
        assert!(info.verified);
        assert_eq!(info.notes, vec!["Unified desktop launcher release."]);
    }

    // An engine-only releases array must never offer an engine release as a launcher update.
    let engine_only = serde_json::to_vec(&serde_json::json!([{
        "tag_name": "v0.4.8",
        "html_url": "https://github.com/YuriPlanet/vera20k/releases/tag/v0.4.8",
        "assets": [{
            "name": "vera20k-0.4.8-macos-arm64.dmg",
            "browser_download_url": "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.8/vera20k-0.4.8-macos-arm64.dmg"
        }]
    }])).unwrap();
    let none_yet =
        parse_github_launcher_release(&engine_only, "0.1.0", "macos").unwrap();
    assert!(!none_yet.update_available);
    assert!(none_yet.latest_version.is_none());
    assert_eq!(none_yet.verification_status, "none");
    assert!(none_yet.error.is_none());
}

#[test]
fn validate_external_url_allows_only_official_https_hosts() {
    assert!(
        validate_external_url("https://github.com/YuriPlanet/vera20k/releases/latest").is_ok()
    );
    assert!(validate_external_url("https://vera20k.org/download/macos").is_ok());
    assert!(validate_external_url("https://downloads.vera20k.org/latest.json").is_ok());
    assert!(validate_external_url("https://discord.gg/kmjRUn5m5F").is_ok());
    assert!(validate_external_url("https://discord.gg/kmjRUn5m5F?x=1").is_err());
    assert!(validate_external_url("https://discord.gg/random-server").is_err());

    for allowed in [
        "https://opengameart.org/content/claimed-by-the-void",
        "https://opengameart.org/content/target-position",
        "https://creatorchords.com/music/circuits/",
        "https://creatorchords.com/music/anemo/",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "https://creativecommons.org/licenses/by/3.0/",
        "https://creativecommons.org/licenses/by/4.0/",
    ] {
        assert!(validate_external_url(allowed).is_ok(), "should allow {allowed}");
        assert!(validate_updater_url(allowed).is_err(), "updater must reject {allowed}");
    }
    assert!(validate_updater_url("https://discord.gg/kmjRUn5m5F").is_err());
    assert!(
        validate_updater_url(
            "https://github.com/YuriPlanet/vera20k/releases/download/v0.4.9/vera20k-launcher-0.4.9-macos-universal.dmg"
        )
        .is_ok()
    );

    for disallowed in [
        "https://opengameart.org/content/other-track",
        "https://opengameart.org/content/claimed-by-the-void?ref=evil",
        "https://opengameart.org/content/target-position#frag",
        "https://creatorchords.com/music/other/",
        "https://creatorchords.com/music/circuits/?dl=1",
        "https://creativecommons.org/licenses/by-nc/4.0/",
        "https://creativecommons.org/licenses/by/4.0/?x=1",
    ] {
        assert!(
            validate_external_url(disallowed).is_err(),
            "should reject {disallowed}"
        );
    }

    assert!(validate_external_url("https://github.com/someone-else/evil").is_err());
    assert!(validate_external_url("http://github.com/YuriPlanet/vera20k").is_err());
    assert!(validate_external_url("file:///etc/passwd").is_err());
    assert!(validate_external_url("https://evil.example.com/payload").is_err());
    assert!(validate_external_url("https://github.com@evil.example.com/x").is_err());
    assert!(validate_external_url("https://github.com:8443/YuriPlanet/vera20k").is_err());
    assert!(validate_external_url("https://github.com/YuriPlanet/vera20k\\evil").is_err());
    assert!(validate_external_url("https://github.com/YuriPlanet/vera20k?q=\"x\"").is_err());
    assert!(validate_external_url("https://github.com/foo bar").is_err());
}

#[test]
fn verify_engine_manifest_handles_manual_and_malformed_fields() {
    let (kp, pub_b64) = make_keypair();
    let future_manifest = format!(
        r#"{{
          "version": "1.0.0",
          "tag": "v1.0.0",
          "updater": 2,
          "update_key": "{pub_b64}",
          "notes": ["Requires newer updater"],
          "files": {{}}
        }}"#
    );
    let sig = sign_b64(&kp, future_manifest.as_bytes());
    assert!(matches!(
        verify_engine_manifest(future_manifest.as_bytes(), &sig, &pub_b64, "macos").unwrap(),
        ManifestOffer::Manual { .. }
    ));

    let bad_tag = future_manifest.replace("v1.0.0", "v9.9.9");
    let bad_tag_sig = sign_b64(&kp, bad_tag.as_bytes());
    assert!(verify_engine_manifest(bad_tag.as_bytes(), &bad_tag_sig, &pub_b64, "macos").is_err());

    let bad_sha = r#"{
          "version": "0.4.8",
          "tag": "v0.4.8",
          "updater": 1,
          "files": {
            "macos": {
              "key": "releases/v0.4.8/vera20k-0.4.8-macos-arm64.dmg",
              "name": "vera20k-0.4.8-macos-arm64.dmg",
              "sha256": "not-hex",
              "size": 1024
            }
          }
        }"#;
    let bad_sha_sig = sign_b64(&kp, bad_sha.as_bytes());
    assert!(verify_engine_manifest(bad_sha.as_bytes(), &bad_sha_sig, &pub_b64, "macos").is_err());
}

#[test]
fn pick_legacy_launcher_asset_prefers_arm64_and_universal_on_macos() {
    let assets = vec![
        GitHubAssetDoc {
            name: "VERA 20000 LAUNCHER_0.2.0_x86_64.dmg".to_string(),
            browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/x86_64.dmg".to_string(),
            size: None,
            digest: None,
        },
        GitHubAssetDoc {
            name: "VERA 20000 LAUNCHER_0.2.0_aarch64.dmg".to_string(),
            browser_download_url: "https://github.com/YuriPlanet/vera20k/releases/download/launcher-v0.2.0/aarch64.dmg".to_string(),
            size: None,
            digest: None,
        },
    ];
    assert_eq!(
        pick_legacy_launcher_asset(&assets, "macos").map(|a| a.name.as_str()),
        Some("VERA 20000 LAUNCHER_0.2.0_aarch64.dmg")
    );
    assert_eq!(
        pick_legacy_launcher_asset(&assets, "macos-x64").map(|a| a.name.as_str()),
        Some("VERA 20000 LAUNCHER_0.2.0_x86_64.dmg")
    );
}

#[test]
fn download_state_prevents_concurrent_downloads_and_releases_on_drop() {
    let st = DownloadState::default();
    let g1 = st.try_begin().expect("first acquire succeeds");
    assert!(st.try_begin().is_err(), "second concurrent acquire must fail");
    st.request_cancel();
    assert!(g1.is_cancelled());
    drop(g1);
    let g2 = st.try_begin().expect("re-acquire succeeds after drop");
    assert!(!g2.is_cancelled());
}

#[test]
fn validate_downloaded_installer_enforces_dir_boundary_and_os_extension() {
    let base = std::env::temp_dir().join(format!(
        "vera_updater_dl_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    let dl_dir = base.join("downloads");
    let outside = base.join("outside");
    fs::create_dir_all(&dl_dir).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let valid_names: &[&str] = if cfg!(target_os = "macos") {
        &["vera20k-0.4.9-macos-arm64.dmg"]
    } else if cfg!(windows) {
        &["vera20k-0.4.9-windows-x64-setup.exe"]
    } else {
        &[
            "vera20k-0.4.9-linux-x64.AppImage",
            "vera20k-launcher-0.4.9-linux-x64.deb",
        ]
    };
    for name in valid_names {
        let ok_file = dl_dir.join(name);
        fs::write(&ok_file, b"ok").unwrap();
        assert!(validate_downloaded_installer_in_dir(ok_file.to_str().unwrap(), &dl_dir).is_ok());
    }
    let bad_ext = dl_dir.join("script.sh");
    let escaped = outside.join(valid_names[0]);
    fs::write(&bad_ext, b"no").unwrap();
    fs::write(&escaped, b"no").unwrap();

    assert!(validate_downloaded_installer_in_dir(bad_ext.to_str().unwrap(), &dl_dir).is_err());
    assert!(validate_downloaded_installer_in_dir(escaped.to_str().unwrap(), &dl_dir).is_err());

    let _ = fs::remove_dir_all(&base);
}
