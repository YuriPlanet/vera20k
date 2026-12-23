//! What a source file and the enabled Cargo features add to
//! `VERA20K_NETWORK_BUILD`, the build hash [`super::agreement::version`]
//! carries. build.rs includes this file; the game compiles it only for its
//! tests.

/// Appends the enabled Cargo features to the build hash's input and returns
/// them, sorted. `variables` are the names of build.rs's environment
/// variables, where Cargo sets `CARGO_FEATURE_<NAME>` for each enabled
/// feature. Only options that leave the shared game unchanged can stay
/// out of the hash. Test groups select tests and Android's `ui-fonts`
/// selects the fallback fonts other platforms already have. The browser
/// thread pool preserves the serial simulation's output order.
pub fn add_features(
    mut add: impl FnMut(&[u8]),
    variables: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut features: Vec<_> = variables
        .into_iter()
        .filter(|name| {
            name.starts_with("CARGO_FEATURE_")
                && !name.starts_with("CARGO_FEATURE_TEST_FOCUS")
                && !name.starts_with("CARGO_FEATURE_TESTS_")
                && !matches!(
                    name.as_str(),
                    "CARGO_FEATURE_WASM_THREADS" | "CARGO_FEATURE_UI_FONTS"
                )
        })
        .collect();
    // An online browser package selects the Web host and WebSocket transport.
    // The optional WebRTC transport only handles LAN binds. Online matches
    // use the same commands and relay protocol with or without it. Keep the
    // offline-only package distinct and count every other feature as usual.
    if features.iter().any(|name| name == "CARGO_FEATURE_WASM_NET") {
        features.retain(|name| {
            !matches!(
                name.as_str(),
                "CARGO_FEATURE_WASM" | "CARGO_FEATURE_WASM_NET" | "CARGO_FEATURE_WASM_LAN"
            )
        });
    }
    features.sort();
    for feature in &features {
        add(feature.as_bytes());
        add(&[0]);
    }
    features
}

/// Appends the file at `path` below the checkout, holding `bytes`, to the
/// build hash's input, so that one source gives one hash on every platform:
/// the path with '/' between its parts, and the bytes with each CRLF as LF,
/// since Git for Windows checks text files out with CRLF line endings.
pub fn add_source(mut add: impl FnMut(&[u8]), path: &str, bytes: &[u8]) {
    add(path.replace('\\', "/").as_bytes());
    add(&[0]);
    // The length comes first. Count the CR bytes to omit, then feed the
    // original slices, keeping each LF. This also applies to binary tables.
    let pairs = memchr::memmem::find_iter(bytes, b"\r\n");
    let omitted = pairs.clone().count();
    add(&((bytes.len() - omitted) as u64).to_le_bytes());
    let mut start = 0;
    if omitted != 0 {
        for cr in pairs {
            add(&bytes[start..cr]);
            start = cr + 1;
        }
    }
    add(&bytes[start..]);
}

#[test]
fn v1_frames_source_bytes_and_sorted_features_without_losing_binary_data() {
    let mut input = Vec::new();
    let mut add = |bytes: &[u8]| input.extend_from_slice(bytes);
    add_source(&mut add, "src\\table.bin", b"\0\xff\r\r\n\r");
    add_source(&mut add, "src/empty", b"");
    let features = ["CARGO_FEATURE_Z", "PATH", "CARGO_FEATURE_A"].map(String::from);
    let watched = add_features(add, features);
    assert_eq!(watched, ["CARGO_FEATURE_A", "CARGO_FEATURE_Z"]);
    assert_eq!(
        input,
        b"src/table.bin\0\x05\0\0\0\0\0\0\0\0\xff\r\n\r\
          src/empty\0\0\0\0\0\0\0\0\0CARGO_FEATURE_A\0CARGO_FEATURE_Z\0"
    );
}

/// A Windows checkout, with '\' between path parts and CRLF line endings,
/// adds what an LF checkout does; a lone CR still counts, at the end too.
#[test]
fn a_windows_checkout_adds_what_an_lf_checkout_does() {
    let add = |path, bytes: &[u8]| {
        let mut input = Vec::new();
        add_source(|part| input.extend_from_slice(part), path, bytes);
        input
    };
    assert_eq!(
        add("src\\main.rs", b"fn main() {}\r\n// a\r\n"),
        add("src/main.rs", b"fn main() {}\n// a\n")
    );
    assert_ne!(add("src/main.rs", b"a\rb\n"), add("src/main.rs", b"ab\n"));
    assert_ne!(add("src/main.rs", b"a\r"), add("src/main.rs", b"a"));
}

#[cfg(test)]
fn feature_bytes(variables: &[&str]) -> Vec<u8> {
    let mut input = Vec::new();
    add_features(
        |part| input.extend_from_slice(part),
        variables.iter().map(|name| name.to_string()),
    );
    input
}

#[test]
fn online_browser_packages_match_the_standard_desktop_release() {
    let desktop = feature_bytes(&[]);
    let online = ["CARGO_FEATURE_WASM", "CARGO_FEATURE_WASM_NET"];
    for extras in [
        &[][..],
        &["CARGO_FEATURE_WASM_THREADS"],
        &["CARGO_FEATURE_WASM_LAN"],
        &["CARGO_FEATURE_WASM_THREADS", "CARGO_FEATURE_WASM_LAN"],
    ] {
        let mut package = online.to_vec();
        package.extend_from_slice(extras);
        assert_eq!(feature_bytes(&package), desktop);
    }
    assert_eq!(
        feature_bytes(&["CARGO_FEATURE_TESTS_APP", "CARGO_FEATURE_TEST_FOCUS"]),
        desktop
    );
    assert_ne!(feature_bytes(&["CARGO_FEATURE_WASM"]), desktop);
}

#[test]
fn browser_transport_does_not_hide_other_feature_differences() {
    let desktop = feature_bytes(&[]);
    for other in ["CARGO_FEATURE_DEV_OVERLAYS", "CARGO_FEATURE_WASM_RULES"] {
        let browser = feature_bytes(&["CARGO_FEATURE_WASM_NET", other, "CARGO_FEATURE_WASM"]);
        assert_eq!(browser, feature_bytes(&[other]));
        assert_ne!(browser, desktop);
    }
}

/// The Android app library names the fallback fonts that a desktop build
/// always has, and adds what a desktop build of its other features does; its
/// dev chord still counts.
#[test]
fn the_android_librarys_fonts_add_no_feature() {
    let android = feature_bytes(&["CARGO_FEATURE_UI_FONTS"]);
    assert_eq!(android, feature_bytes(&[]));
    assert_ne!(
        feature_bytes(&["CARGO_FEATURE_UI_FONTS", "CARGO_FEATURE_DEV_OVERLAYS"]),
        android
    );
}
