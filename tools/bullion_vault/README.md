# VERA20k Extended

The optional mod in [data/Mods/BullionVault](../../data/Mods/BullionVault) brings the Trade Center, the Unit Command Panel and Firefinder together. The two INI roots load the player's Yuri's Revenge rules and art first. The archive contains only the mod's additions.

## Build a player ZIP

Run these commands from the repository root with Python 3.12 or later.

```sh
python3 tools/bullion_vault/package.py VERA20kExtended.zip
python3 tools/bullion_vault/package.py --check VERA20kExtended.zip
python3 -m unittest tools.bullion_vault.test_package
```

Install the ZIP with **Options → Mods → Add Mod**, or copy the runtime folder into **Mods** as `VERA20kExtended`. Packaging generates `mod-files.txt` for **Check Files**. Desktop packages carry the ZIP in **BundledMods**. On first launch the game installs it alongside any older `BullionVault` folder and leaves the player's current selection alone. Later launches respect edits, renames and deletions.

## Unit commands and vehicles

Select a unit to open the drawer. With mixed forces, click a portrait to isolate a type. Drag up to float the panel and pull it back to dock. Treasury can stay open while giving orders.

Build a Battle Lab and produce Firefinder at an Allied War Factory for $900. The vehicle, turret and production portrait match the [standalone Firefinder](../../data/Mods/Firefinder). Keep the seven runtime files in sync when updating the vehicle.

The `[HUD]` section in `mod.ini` enables the panel for this mod. Explicit player settings under `[VERA]` in `VERA.INI` take precedence. The mod leaves that file untouched.

## Rebuild the modules

The release uses the checked-in WebAssembly modules. To reproduce them with Node and the [VERA20k TypeScript SDK](https://github.com/YuriPlanet/wasm-sdk/tree/83628381d659f7b490ebba450504f7770864b642/typescript), check out that revision and run `npm ci` in its `typescript` folder. Set `SDK` to the path of that folder.

```sh
cd tools/bullion_vault
node build.mjs "$SDK" --check
node test-bonds.mjs
```

Omit `--check` to regenerate both modules. Run `node check/trends.mjs` for the market history and `node check/balance.mjs 4032` for the longer paired lending and borrowing tests. The checks run the same modules shipped to players with simulated balances and inputs.

## Treasury

Select a completed Trade Center to open Treasury. On a wide screen the tabs sit under the chart, leaving the full height of the drawer for six offers. On a narrow screen the chart moves to the floating window. If there is too little space beside the command buttons, the drawer sits above the bar.

Drag the chart or the space beside the tabs upward to detach the drawer, or click the up arrow. Drag the title bar to move the window and pull it down to dock again. Drag the drawer's left edge to set its width. Each player keeps their own layout. Treasury starts closed in a new match.

The rules module generates six listings with a mix of lending and borrowing. Offers expire independently of existing contracts. The client sends the selected bank, action, listing ID and displayed price. The rules validate the owner and quote. Each house has six contract slots, and its holdings survive selling or losing the building. Interest settles every game second, with income credited before debts. An unpaid loan remains due. The ~ before a repayment amount marks a current estimate including unsettled interest. Repayment uses the amount due when the order arrives and rejects estimates that differ by more than one second of interest.

The shared rate moves between 0% and 5%. A recent change biases the next step in the same direction, with a pull toward 2.5%. Only the displayed history is smoothed. The chart preserves the current rate. The expected floating lending premium is 0.2 percentage points per game minute. Floating borrowers receive the corresponding discount.

The two modules share the contract representation and price function in `terms.ts`. Fixed payments are discounted at a yield that moves by a tenth of the market change. Floating payments and their discount rate move together. Demand also affects quotes. The price approaches face value at maturity.

Use matching modules from the same version. Keep the previous package for games started with it. The version 2 UI uses the engine's draggable nodes, image sizing and Escape-only dismissal.

## Artwork

The VERA20K Trade Center contributors rendered the Bullion Vault, construction stages, damage and lift from an original Blender model. The 60×48 construction cameo uses a low-angle render of the same model, with scenery, highlights and lettering drawn on the pixel grid. The Treasury drawer and window use blue and red certificates with a gilt seal. The chart uses small stroke images for each direction and slope. The PNGs are runtime data in `data/Mods/BullionVault`. The project’s [contribution terms for code and data](../../CONTRIBUTING.md#license-terms-for-contributions) apply to these files under [GPLv3](../../LICENSE-GPL) with the [project’s additional terms](../../LEGAL.md#additional-terms). The player's installation supplies the surrounding buildings, terrain and fire effects.

Only Allied countries can build the bank. The Allied Construction Yard and radar prerequisites put it at tech level 3. The rules module checks for an Airforce Command HQ (GAAIRC or AMRADR) so captured Soviet or Yuri radar alone cannot unlock it. Capturing a completed bank still works.

The 3×3 bank has 750 HP and steel armour. The vault opens directly onto a worn concrete pad with clipped corners. The pad and its shadow appear throughout construction and remain in the damaged pose. The 240 × 200 building pictures use matched colour masks. The lock face and outer ring take the owner's colour during construction and in both building poses. A brass crossbar spans the centre of the lock. The second half of each animation holds shadows. The 25 construction poses use the same timing as the Allied Battle Lab under the default rules. The body has normal and damaged poses. The game draws two fires at the positions in `vault-art.ini`.

An accepted order can play one 90-frame lift trip. Orders at that bank during the trip share the animation, even if another player captures it. Each bank tracks its own lift. At half health or below the bank can still trade, but the lift stays parked for new orders. The lift picture covers only moving parts so the owner's colours remain visible.
