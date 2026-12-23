"""Stage the historical save fixture writer in a disposable release checkout.

Run this file from the root of the fixture's clean, detached checkout.
Build and invoke the resulting snapshot-layout binary as in README.md.
"""
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = Path.cwd()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def main():
    commits = {
        git("rev-parse", f"{tag}^{{commit}}"): tag
        for tag in ("v0.3.8", "v0.3.9", "v0.4.0", "v0.4.3", "v0.4.9")
    }
    commits["eb05f451e965337534a68d631a2217a242271b36"] = "main-eb05f451e"
    commits["41f140f93db4d28dcc5b8f4f4a839593bf8de787"] = "main-41f140f93"
    commits["6d6caa108e36043ed690d07a12923d15b3cdc3de"] = "main-6d6caa108"
    commits["ffe8b25afb8cb45050a0097bd5578d41bdb0bba6"] = "main-ffe8b25af"
    commits["93ab2ce86bdc5a4a6cfd97651ff628c68db7cfb8"] = "main-93ab2ce86"
    commits["06789b62bf74ce8d782e0b734a8568561f52c687"] = "main-06789b62b"
    commits["8d55b4a73e9dca60dae7efdcfdf3221823f00ef3"] = "main-8d55b4a73"
    commits["8852f7a762edfd4097a53b1e35bc44393fd1fc19"] = "main-8852f7a76"
    commits["bc55c35e740e8cfeb56973f784b762a908c318bb"] = "main-bc55c35e7"
    commits["30e9a0f3839bf78e5cbba2dbd0a4c85995701b89"] = "main-30e9a0f38"
    commits["a33fcac81db63ff3dc4d39000b4d87e0930204e4"] = "main-a33fcac81"
    commits["d17e45e42866f3506baf74ee31c22f3471f16e61"] = "main-d17e45e42"
    commits["2e39b88dde2230909dffc491638fc831e9232b30"] = "main-2e39b88dd"
    commits["2e67ebaa84545e3317e2273162ac5c2a72b3e1f1"] = "main-2e67ebaa8"
    commits["fb29ff47307cea7f0615774ab49932841156799d"] = "main-fb29ff473"
    commits["b268ba798a3f24d88c14218f82a5222165f841f7"] = "main-b268ba798"
    commits["0b918d0535c0944b07c013b5921aec44b2c59228"] = "main-0b918d053"
    commits["c3609b58aea0f0e261252dc89e6ec78c287073b8"] = "main-c3609b58a"
    commits["a17a144ca3b40bedcb8b615a982f9f3b4a9c3d1b"] = "main-a17a144ca"
    commits["1ec2905bba884f3accd844957f916f60e585cf72"] = "npatch-1ec2905bba"
    commits["91a672bbb1532e356378546b066d19b8ae75acca"] = "main-91a672bbb"
    commits["3d1927ff99c8b841c9a36a711231e0a4d66a9f74"] = "main-3d1927ff9"
    commits["349f00abaeaa2703a3318f37bade2a3353ede111"] = "sparse-349f00aba"
    commits["384dc4046077ae52ed7a62163fe5309a04950b8f"] = "main-384dc4046"
    commits["272bc4f52b4ebbe655b737854b8a0dbff02c9a50"] = "storms-272bc4f52"
    commits["96902ab33b64ab89151f3d4287c8c6456c44627c"] = "vera-ai-96902ab33"
    commits["7c66571131f0dcb74e8396535ae712fda660b409"] = "vera-commander-7c6657113"
    commits["640d23603227306ae302444a65141603d310f7d5"] = "ra2-drop-640d23603"
    commits["164fa3ba343530ba09ce71387ac6c58035733bae"] = "ra2-drop-164fa3ba3"
    commits["a37147b3fcd990e30d39bc4a896bb0708bf8aab1"] = "main-a37147b3f"
    commits["e54fc3786ed7c11a1493060f56e932ffa04db33e"] = "brutal-queues-e54fc3786"
    commits["a4464d4c868bb6ce199f632657e5f658490a909a"] = "brutal-queues-a4464d4c8"
    commits["7f10b24a6ed253019afe6cf5caa98fad91a51aae"] = "ra2-ai-7f10b24a6"
    commits["d544daedbf622d3231621b5aba6475502cccc06d"] = "derelicts-d544daedb"
    commits["b27dea44e82993331dc9cd42c6b0363b19fa2165"] = "main-manager-stores"
    commits["f62cad1ae93fa379b3757ae94d57d1ec329f12e2"] = "derelict-manager-stores"
    commits["4a3b3ab311f85f5cdc54ee5e3cdfa43c3faec370"] = "ra2-ai-4a3b3ab31"
    commits["4ffbf189b55017629b34a8c32742af64d07e556e"] = "main-4ffbf189b5"
    commits["a91ae1cbb381febe433f19600ac114890b2dd4c1"] = "main-a91ae1cbb3"
    commits["9b32d6cbd2468b73e61a88d87ec400cd0874d30a"] = "main-9b32d6cbd2"
    commits["f5624a8bac8ca42a18214349cc8eebcd8b925856"] = "main-f5624a8ba"
    commits["2fa56e65bf4c326eaf4edca735c5bf4587a7028f"] = "main-2fa56e65b"
    commits["ccccbcf1d3f08fb2113e16feb81e25d2de94d451"] = "main-ccccbcf1d"
    commits["26715e34eadf4c5208c984889543874c96f15e32"] = "main-26715e34e"
    commits["05756bb86518e32593226bae5eed36f3e841c4eb"] = "bot-seats-05756bb86"
    commits["c6e403ccd7272aac5c3c93f7dd0407f3fa4a9d4f"] = "phobos-shields-c6e403ccd"
    commits["0e5acfe8e393bc43b8098d1cb69963083f4a1adc"] = "phobos-ore-spawners-0e5acfe8e"
    commits["b6e9c163db0a0e254b301c56b4de178c8296e827"] = "phobos-pip-scale-b6e9c163d"
    commits["5b310138ac15a89a1841ca019b0e3934ced2bad3"] = "per-factory-5b310138a"
    commits["868d0ea9193e6ac095cb89d6cf255b94ee289d4c"] = "phobos-falling-damage-868d0ea91"
    commits["b60ed8ef487098469234f737dffa6ae9a64f5741"] = "phobos-ore-gathering-b60ed8ef4"
    commits["5cf991de3defbe7d1b044cb4a9b4f3ba054b7b0f"] = "phobos-alternate-flh-ports-5cf991de3"
    commits["b4bac9ef9e203d66c18a6b55a119fcdbc47f9b76"] = "phobos-crate-improvements-b4bac9ef9"
    commits["524eb5206f8e22119b46f7cae2c575ccb2e922df"] = "phobos-heal-base-no-scatter"
    commits["601c371f9b2690edf39364b9c5906c8cb32f7783"] = "phobos-missing-cameo"
    commits["abb143b0eacd0fcdc8afca3bdf48a37aef444962"] = "phobos-veinhole-weeds"
    commits["88e5cda1c89a80155f65316f4fe5634d397c0443"] = "phobos-timer-blink-color"
    commits["a169875fd61b8ae58295fb6194693fedda55ad70"] = "phobos-keep-target-on-move"
    commits["8f313e2d829facfa02bb6fb99dbb946a14a7e34f"] = "phobos-destroy-anim"
    commits["cf04c93238a51211b8dfc7991406614a9ca56a16"] = "phobos-prone-speed-land-only"
    commits["433b2604b0bdf5c4e769587788ffce8db3bafd82"] = "phobos-prone-speed-and-keep-target"
    commits["6a94808c228ed8e9f5e6a5c9d36f4ec6d9ead7e9"] = "phobos-deploy-direction"
    commits["07d5f2ed83210f5a6a592d3b29e231a3cafb4f1b"] = "astar-corridor"
    commits["15140f9f7f9ac6f12eab53d4154651412b1dfdb9"] = "move-together"
    commits["529628ff6f3fb287a840f37f1be318982098d177"] = "adaptive-commander"
    commits["c6f9726e24ae701799f8244c9570873929017c8e"] = "classified-cameos"
    tag = commits.get(git("rev-parse", "HEAD"))
    if not tag or git("branch", "--show-current") or git("status", "--porcelain", "-uno"):
        raise SystemExit("Run in a clean, detached checkout of a listed fixture revision.")

    staged = ROOT / "target" / "save-fixture-writer"
    staged.mkdir(parents=True, exist_ok=True)
    if (ROOT / "src/rules/asset_binding.rs").is_file():
        (staged / "bindings.rs").write_text(
            "pub(crate) use vera20k_core::rules::asset_binding::{\n"
            "    bind_rules_art_metadata, bind_rules_asset_closure,\n"
            "};\n",
            encoding="utf-8",
        )
    else:
        helpers = (ROOT / "src/app/loading/init_helpers.rs").read_text(encoding="utf-8")
        begin = helpers.index("pub(crate) fn bind_rules_art_metadata(")
        end = helpers.index("/// Palette variants", helpers.index("pub(crate) fn bind_rules_asset_closure("))
        imports = (
            "use vera20k_core::assets::asset_manager::AssetManager;\n"
            "use vera20k_core::rules::{ini_parser::IniFile, ruleset::RuleSet,"
            "effect_asset_catalog::tolerant_anim_class_roots};\n"
        )
        (staged / "bindings.rs").write_text(imports + helpers[begin:end], encoding="utf-8")
    (staged / "scenario.rs").write_bytes((HERE / "scenario.rs").read_bytes())
    assets = staged / "assets"
    assets.mkdir(exist_ok=True)
    (assets / "COMPATGLOW.SHP").write_bytes((HERE / "COMPATGLOW.SHP").read_bytes())
    tube_body = 'panic!("this release has no tunnel fixture at {path:?}")'
    if tag == "v0.3.9":
        source = ROOT / "src/sim/movement/tube_movement.rs"
        text = source.read_text(encoding="utf-8")
        marker = "#[cfg(all(test, tests_sim_movement))]\nmod tests {"
        if text.count(marker) != 1:
            raise SystemExit("Cannot locate the historical tube movement fixture.")
        tube = (HERE / "tunnel.rs").read_text(encoding="utf-8")
        fixture_module = '#[cfg(feature = "test-support")]\npub mod fixture {\n' + tube
        source.write_text(text.replace(marker, fixture_module), encoding="utf-8")
        tube_body = (
            "let (sim, terrain) = sim::movement::tube_movement::fixture::historical_tunnel();\n"
            "writer::write_world(sim, terrain, path, sim::scenario_session::ScenarioGameMode::Skirmish, writer::STANDARD)"
        )
    dispatch = "fn write_tunnel(path: &std::path::Path) {\n" + tube_body + "\n}\n"
    if tag == "v0.4.0":
        dispatch += (HERE / "alpha.rs").read_text(encoding="utf-8")
    else:
        dispatch += 'fn write_alpha(_: &std::path::Path) { panic!("alpha requires v0.4.0") }\n'
    if tag == "main-a17a144ca":
        dispatch += (HERE / "warp.rs").read_text(encoding="utf-8")
    else:
        dispatch += 'fn write_temporal(_: &std::path::Path) { panic!("temporal requires the warp-flag writer") }\n'
    if tag.startswith("brutal-queues-"):
        production = ROOT / "src/sim/production"
        (production / "save_fixture.rs").write_bytes((HERE / "commander.rs").read_bytes())
        with (production / "mod.rs").open("a", encoding="utf-8") as module:
            module.write('\n#[cfg(feature = "test-support")]\npub mod save_fixture;\n')
        dispatch += """
fn write_commander(path: &std::path::Path) {
    use std::io::Write;
    use sim::production::save_fixture::{INI, populate, verify};
    use sim::snapshot::storage::{self, StorageMode};
    let temp = tempfile::tempdir().unwrap();
    let plain = temp.path().join("commander.sav");
    writer::write(&plain, false, writer::Scenario { ini: INI, populate, verify });
    let bytes = std::fs::read(plain).unwrap();
    let stored = storage::encode(&bytes, StorageMode::Zlib).unwrap();
    assert_eq!(storage::decode(&stored).unwrap(), bytes);
    std::fs::File::create_new(path).unwrap().write_all(&stored).unwrap();
}
"""
    else:
        dispatch += 'fn write_commander(_: &std::path::Path) { panic!("commander requires the Brutal queues writer") }\n'
    if tag == "v0.4.9":
        dispatch += (HERE / "units.rs").read_text(encoding="utf-8")
    else:
        dispatch += 'fn write_units(_: &std::path::Path) { panic!("units requires v0.4.9") }\n'
    (staged / "revision_cases.rs").write_text(dispatch, encoding="utf-8")
    (ROOT / "src/bin/snapshot-layout.rs").write_bytes((HERE / "main.rs").read_bytes())


if __name__ == "__main__":
    main()


