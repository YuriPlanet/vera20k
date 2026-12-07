//! The app's direct present paths encode the shared colour-vision filter
//! (moved from `render::color_vision`'s tests, which no longer build beside
//! the app's sources).

/// Synchronous loading repaints present outside the frame loop. Any new
/// direct present path must encode the shared filter too, or the screen
/// briefly returns to uncorrected colours during a map load.
#[test]
fn every_direct_present_path_encodes_the_shared_filter() {
    // `concat!` keeps this test's own source from matching itself if the
    // scan is ever widened to include `src/render`.
    const PRESENT: &str = concat!("output.present", "(");
    // The frame loop presents through the hand-off thread
    // (`GpuContext::hand_off_frame`), the loading repaints directly.
    const HAND_OFF: &str = concat!("hand_off_frame", "(");
    const ENCODE: &str = concat!("encode_color_vision", "(");

    fn visit(dir: &std::path::Path, checked: &mut usize) {
        for entry in std::fs::read_dir(dir).expect("read source directory") {
            let path = entry.expect("read source entry").path();
            if path.is_dir() {
                visit(&path, checked);
                continue;
            }
            if !path.extension().is_some_and(|ext| ext == "rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("read source file");
            let lines: Vec<&str> = source
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            let presents = lines
                .iter()
                .filter(|line| line.contains(PRESENT) || line.contains(HAND_OFF))
                .count();
            if presents == 0 {
                continue;
            }
            // A file with two presents but one encode is exactly the
            // regression this guards, so compare counts, not presence.
            let encodes = lines.iter().filter(|line| line.contains(ENCODE)).count();
            assert!(
                encodes >= presents,
                "{} presents {presents} frame(s) but encodes the shared colour-vision filter only {encodes} time(s)",
                path.display()
            );
            *checked += presents;
        }
    }

    let mut checked = 0;
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app"),
        &mut checked,
    );
    assert!(
        checked >= 5,
        "expected the frame loop and the loading repaints, found {checked}"
    );
}
