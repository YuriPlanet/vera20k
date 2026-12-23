# Trade Center

The optional mod in [data/Mods/BullionVault](../../data/Mods/BullionVault) adds a bank to skirmish games. The two small INI roots include the player's own Yuri's Revenge rules and art first, then register the bank and its lift. The archive contains only the mod's additions.

## Build a player ZIP

Run these commands from the repository root with Python 3.12 or later.

```sh
python3 tools/bullion_vault/package.py BullionVault.zip
python3 tools/bullion_vault/package.py --check BullionVault.zip
python3 -m unittest tools.bullion_vault.test_package
```

Install the ZIP with **Options → Mods → Add Mod**, or copy the runtime folder into **Mods**. Packaging generates `mod-files.txt` so players can verify the installed copy with **Check Files**. Desktop packages carry the ZIP in **BundledMods**. On first launch the game installs it through the regular mod importer and leaves the player's current selection alone. Later launches respect edits, renames, and deletions.

## Rebuild the modules

The release uses the checked-in WebAssembly modules. To reproduce them with Node and the [VERA20k TypeScript SDK](https://github.com/YuriPlanet/wasm-sdk/tree/83628381d659f7b490ebba450504f7770864b642/typescript), check out that revision and run `npm ci` in its `typescript` folder. Set `SDK` to the path of that folder.

```sh
cd tools/bullion_vault
node build.mjs "$SDK" --check
node test-bonds.mjs
```

Omit `--check` to regenerate the catalog, opening market, and both modules after a change. The rules module owns the offer rotation, order validation, balances, repayments and outstanding contracts. The client submits a quote ID and the selected building. The two modules share the contract format in `terms.ts` and values in `offers.json`. Keep both in sync when changing the sidebar.

## Artwork

The VERA20K Trade Center contributors rendered the Bullion Vault, construction stages, damage and lift from an original Blender model. The 60×48 construction cameo uses a low-angle render of the same model, with scenery, highlights and lettering drawn on the pixel grid. The War Bonds panels and controls were drawn for this mod, with generated illustrations for the certificates. The PNGs are runtime data in `data/Mods/BullionVault`. The project’s [contribution terms for code and data](../../CONTRIBUTING.md#license-terms-for-contributions) apply to these files under [GPLv3](../../LICENSE-GPL) with the [project’s additional terms](../../LEGAL.md#additional-terms). The player's installation supplies the surrounding buildings, terrain and fire effects.

Only Allied countries can build the bank. The Allied Construction Yard and radar prerequisites put it at tech level 3. The rules module checks for an Airforce Command HQ (GAAIRC or AMRADR) so captured Soviet or Yuri radar alone cannot unlock it. Capturing a completed bank still works.

The 3×3 bank has 750 HP and steel armour. The vault opens directly onto a worn concrete pad with clipped corners. The pad and its shadow appear throughout construction and remain in the damaged pose. The 240 × 200 building pictures use matched colour masks. The lock face and outer ring take the owner's colour during construction and in both building poses. A brass crossbar spans the centre of the lock. The second half of each animation holds shadows. The 25 construction poses use the same timing as the Allied Battle Lab under the default rules. The body has normal and damaged poses. The game draws two fires at the positions in `vault-art.ini`.

An accepted order can play one 90-frame lift trip. Orders at that bank during the trip share the animation, even if another player captures it. Each bank tracks its own lift. At half health or below the bank can still trade, but the lift stays parked for new orders. The lift picture covers only moving parts so the owner's colours remain visible.
