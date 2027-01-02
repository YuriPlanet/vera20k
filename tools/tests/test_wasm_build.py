"""The opt-in package cannot leak networking into a later single-player build."""
from pathlib import Path
import re
import tempfile
import unittest

from tools.wasm.build import package_dropship_scenes, package_fonts, package_host, validate_proxy_url

ROOT = Path(__file__).resolve().parents[2]


class WasmBuildTests(unittest.TestCase):
    def test_proxy_override_requires_an_origin_and_secure_remote_transport(self):
        validate_proxy_url(None)
        validate_proxy_url('wss://proxy.example:9443')
        validate_proxy_url('ws://localhost:8788')
        for invalid in ('', 'ws://proxy.example', 'wss://proxy.example/game',
                        'wss://user@proxy.example', 'wss://proxy.example?',
                        'wss://proxy.example:0', 'wss://proxy.example:bad'):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                validate_proxy_url(invalid)

    def test_single_player_rebuild_retires_network_scripts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            network, single, output = (root / name for name in ('network', 'single', 'output'))
            network.mkdir()
            single.mkdir()
            package_host(network, output, True)
            self.assertIn("import './network.js';", (output / 'host.js').read_text())
            self.assertTrue((output / 'lobby.js').is_file())
            page = (output / 'index.html').read_text(encoding='utf-8')
            self.assertIn('Online play can share selected maps and their previews', page)
            referenced = set(re.findall(r'\./(assets/[^"\')]+)', page))
            self.assertTrue(referenced)
            expected_assets = {
                'assets/favicon.png',
                'assets/hero.webp', 'assets/logo.webp', 'assets/yuriplanet.svg',
                'assets/fonts/chakra-petch-700-latin.woff2',
                'assets/fonts/chakra-petch-700-latin-ext.woff2',
                'assets/fonts/chakra-petch-OFL.txt',
                'assets/fonts/ibm-plex-sans-latin.woff2',
                'assets/fonts/ibm-plex-sans-latin-ext.woff2',
                'assets/fonts/ibm-plex-sans-OFL.txt',
                'assets/fonts/jetbrains-mono-500.woff2',
                'assets/fonts/jetbrains-mono-OFL.txt',
            }
            self.assertTrue(referenced <= expected_assets, referenced - expected_assets)
            for asset in sorted(expected_assets):
                self.assertTrue((output / asset).is_file(), asset)
            self.assertFalse(any(p.name.startswith('.') for p in (output / 'assets').rglob('*')))
            host_js = (output / 'host.js').read_text(encoding='utf-8')
            self.assertEqual(host_js.count('await init();'), 1)
            self.assertRegex(host_js, r'await init\(\);\n\s+if \(engine\.initThreadPool\) \{')
            self.assertFalse((output / 'lan_rtc.js').exists())
            package_host(network, output, True, lan=True)
            self.assertIn("import './lan_rtc.js';", (output / 'host.js').read_text())
            leaf = output / 'pkg/snippets/vera20k-app-leaf-0123456789abcdef'
            leaf.mkdir(parents=True)
            (leaf / 'map_library.js').touch()
            (leaf / 'pointer_lock.js').touch()
            package_host(single, output, False)
            self.assertFalse((leaf / 'map_library.js').exists())
            self.assertTrue((leaf / 'pointer_lock.js').exists())
            self.assertFalse((output / 'lan_rtc.js').exists())
            self.assertNotIn('network.js', (output / 'host.js').read_text())
            self.assertFalse((output / 'network.js').exists())
            self.assertFalse((output / 'lobby.js').exists())
            self.assertIn('Single player.', (output / 'index.html').read_text())

    def test_package_names_its_build_in_the_footer(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package_host(root, root / 'output', False, label='Build v1 · fast · single player')
            page = (root / 'output' / 'index.html').read_text(encoding='utf-8')
            self.assertIn('<span id="build">Build v1 · fast · single player</span>', page)
            self.assertNotIn('Unpackaged page', page)

    def test_host_serves_the_skirmish_map_as_a_separate_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package_host(root, root / 'output', False)
            name = 'Arctic_Circle_16_Ice_Passages.map'
            self.assertEqual((root / 'output' / 'Maps' / name).read_bytes(),
                             (ROOT / 'data' / 'Maps' / name).read_bytes())

    def test_engine_package_ships_the_ice_terrain_files(self):
        with tempfile.TemporaryDirectory() as directory:
            stage = Path(directory)
            package_host(stage, stage / 'out', False)
            for name in ('vera_ice.mix', 'vera_ice_tiles.ini'):
                self.assertEqual((stage / 'out/pkg/Terrain' / name).read_bytes(),
                                 (ROOT / 'data' / 'Terrain' / name).read_bytes())

    def test_package_carries_the_files_the_engine_fetches_before_starting(self):
        # src/render/text_engine/web_fonts.rs PRELOADS: the engine embeds neither.
        with tempfile.TemporaryDirectory() as directory:
            fonts = Path(directory) / 'fonts'
            package_fonts(fonts)
            for name in ('NotoSans-VF.ttf', 'Unifont-CJK-15.bin', 'OFL-Unifont.txt'):
                self.assertTrue((fonts / name).is_file(), name)

    def test_package_carries_every_dropship_scene_the_engine_names(self):
        source = (ROOT / 'src/app/dropship_screen.rs').read_text(encoding='utf-8')
        named = {path.rsplit('/', 1)[-1] for path in re.findall(r'\$scene!\("([^"]+)"\)', source)}
        self.assertEqual(len(named), 10)
        with tempfile.TemporaryDirectory() as directory:
            scenes = Path(directory) / 'dropship'
            package_dropship_scenes(scenes)
            self.assertEqual({path.name for path in scenes.iterdir()}, named)


if __name__ == '__main__':
    unittest.main()
