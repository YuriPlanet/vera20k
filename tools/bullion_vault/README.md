# VERA20k Extended

The optional mod in [data/Mods/BullionVault](../../data/Mods/BullionVault) combines jet loadouts, field refueling, the Treasury, the Unit Command Panel and Skywarden. The two INI roots load the player's Yuri's Revenge rules and art first. The archive contains only the mod's additions.

## Build a player ZIP

Run these commands from the repository root with Python 3.12 or later.

```sh
python3 tools/bullion_vault/package.py VERA20kExtended.zip
python3 tools/bullion_vault/package.py --check VERA20kExtended.zip
python3 -m unittest tools.bullion_vault.test_package
```

Install the ZIP with **Options → Mods → Add Mod**, or copy the runtime folder into **Mods** as `VERA20kExtended`. Packaging generates `mod-files.txt`, the [file list](../../docs/en/modding.md#a-mods-file-list) that tells a complete copy from a changed one. Desktop packages carry the ZIP in **BundledMods**. On first launch the game installs it alongside any older `BullionVault` folder and leaves the player's current selection alone. Later launches respect edits, renames and deletions.

## Unit commands and radar

Select a unit to open the drawer. With mixed forces, click a portrait to isolate a type. Drag up to float the panel and pull it back to dock. Treasury can stay open while giving orders.

Build a Battle Lab and train Skywarden at an Allied War Factory for $900. Keep your radar powered. In a local skirmish, select the vehicle to adjust the scan mode, arc and elevation. Extended draws the antenna at its full scan bearing. **Smooth unit movement** interpolates the antenna and the green field between ticks.

Keep `Skywarden.glb`, `Skywarden.mask.png` and `graphics.ini` together. The GLB contains the body with its rolling tracks, the rotating mount and the tilt poses. The mask supplies team colours. The [standalone Skywarden](../../data/Mods/Firefinder) uses its own voxel art and animation. Both versions share `vehicle.ini` and `DXSGNL.png`.

The `[HUD]` section in `mod.ini` enables the panel and local radar for this mod. Explicit player settings under `[VERA]` in `VERA.INI` take precedence. The mod makes no changes to that file.

`tc-rules.ini` enables `[General] SpySatPasses=yes`. With Fog of War on, powered Spy Satellite Uplinks share one pass per game minute. A pass crosses one of five strips in 20 seconds and reveals each point for six seconds. The direction reverses each minute. With fog off, SpySat keeps its usual whole-map reveal.

## Airfield operations

Select a Harrier or Black Eagle, or a group of the same type. Choose **AA missile** to intercept aircraft, **Air to ground** for the jet’s usual missile, or **Bomb** to dive towards a ground target, drop one unguided bomb and climb away. The jet releases before it reaches the target. The bomb carries the jet’s forward speed and falls away as the jet pulls up. Use **Force fire** to bomb an empty cell. The highlighted button selects the next load. The label beside the fuel gauge shows what the jet carries now. A docked jet can switch immediately. An airborne one changes weapons when it lands.

With **AA missile** loaded, a Harrier or Black Eagle automatically fires at an enemy aircraft within 13½ cells while flying to a destination or circling it. It holds fire on the way back to base.

A move order sends the jet into a banked holding pattern around the destination. As soon as it uses its last missile or bomb, the jet returns to an airfield to rearm and refuel. It also returns at 15% fuel, or sooner if the trip needs a larger reserve. **Return** calls it back manually. If no pad is available, the jet keeps trying while it has fuel. A jet that runs out of fuel in the air crashes.

Hold **Z** (Planning Mode), click the waypoints in order, then release **Z** to fly the route. For a bombing run, plot the approach and attack the target. For a patrol, place at least three waypoints and click the first one again before releasing **Z**. Returning to base cancels the rest of the route, including patrol loops and any waypoints after the last shot.

The two aircraft sections in `flight.ini` name the alternate weapons with `Flight.AA` and `Flight.Bomb`. Their `Fuel.Range` is the number of cells a full tank covers at cruise speed. Every moment in flight counts, including circling. The same large-map bonus applies as for ground vehicles. The airfield services jets separately from the Fuel Trucks. Computer-controlled aircraft and scripted flights keep their usual missions.

## Fuel and oil

Ground vehicles with `Fuel.Range` consume fuel by distance while driving. When stationary, they burn 30% of their normal cruising rate. A parked vehicle starts a new refill at 90% fuel so the truck can move on between visits. Select a vehicle to read its remaining range. A group's gauge shows its shortest range. Select the amber low-fuel warning to isolate vehicles at or below 20%. At zero, the vehicle keeps its weapon and moves at a quarter of normal speed. The range grows on maps longer than 180 cells, reaching 1.8 times the usual range at 500. Miners, MCVs, ships and infantry use their ordinary rules.

A $600 Fuel Truck starts empty. Its own engine can always drive to a powered Oil Refinery. Only a truck parked at one of its two exterior pumps can load cargo. Each truck carries up to six full refills. Select one or two trucks and click your refinery to send them there yourself.

**Auto** sends trucks to vehicles at or below 90% fuel and plans ahead on long marches. Stranded vehicles take priority. When fuel is scarce, a truck can leave with a partial load to answer a live call. For a long march, trucks use the lead time to load for the column. Trucks pull up beside one vehicle at a time. Passing vehicles keep their orders. **Hold** parks a truck and lets it supply adjacent vehicles. A manual move overrides dispatch until shortly after arrival. Use Auto to resume immediately.

Every faction can build an Oil Refinery after a War Factory. Each powered refinery stores six loads and makes one every 240 simulation frames. An owned Oil Derrick adds 50% production, up to two. Select the refinery to see its stock. War Factories, Service Depots and captured Oil Derricks can still service ordinary vehicles locally. The Treasury handles bonds and loans.

Build a **Fuel Storage Bunker** for $600 after your first refinery. Within eight cells of the nearest powered refinery you own, each bunker takes up to six spare loads once the refinery is full. The reserve automatically feeds the pumps as trucks load. Measure the distance between building centres. Select the bunker to check its stock and connection. A disconnected bunker keeps its fuel. Capturing it takes its contents too, while destroying it loses the stored fuel.

Map authors can set `Fuel.Initial` to the initial fill percentage. Use `Fuel.Cargo` in vehicle loads, `Fuel.Radius` for base service range or 1 for a truck, `Fuel.Production` in frames per load and `Fuel.Well` on oil producers. A building with only `Fuel.Cargo` and no production, pump radius or well acts as a reserve. The mod declares the fuel variables in `rules/vera.json`. Load the matching engine and mod together.

## Rebuild the modules

The release uses the checked-in WebAssembly modules. To reproduce them with Node and the [VERA20k TypeScript SDK](https://github.com/YuriPlanet/wasm-sdk/tree/83628381d659f7b490ebba450504f7770864b642/typescript), check out that revision and run `npm ci` in its `typescript` folder. Set `SDK` to the path of that folder.

```sh
cd tools/bullion_vault
node build.mjs "$SDK" --check
node test-bonds.mjs
```

Omit `--check` to regenerate both modules. Run `node check/trends.mjs` for the market history and `node check/balance.mjs 4032` for the longer paired lending and borrowing tests. The checks run the same modules shipped to players with simulated balances and inputs.

## Treasury

Select your Treasury to open the bond market. On a wide screen the tabs sit under the chart, leaving the full height of the drawer for six offers. On a narrow screen the chart moves to the floating window. If there is too little space beside the command buttons, the drawer sits above the bar.

Drag the chart or the space beside the tabs upward to detach the drawer, or click the up arrow. Drag the title bar to move the window and pull it down to dock again. Drag the drawer's left edge to set its width. Each player keeps their own layout. Treasury starts closed in a new match.

The rules module generates six listings with a mix of lending and borrowing. Offers expire independently of existing contracts. The client sends the selected bank, action, listing ID and displayed price. The rules validate the owner and quote. Each house has six contract slots, and its holdings survive selling or losing the building. Interest settles every game second, with income credited before debts. An unpaid loan remains due. The ~ before a repayment amount marks a current estimate including unsettled interest. Repayment uses the amount due when the order arrives and rejects estimates that differ by more than one second of interest.

The shared rate moves between 0% and 5%. A recent change biases the next step in the same direction, with a pull toward 2.5%. Only the displayed history is smoothed. The chart preserves the current rate. The expected floating lending premium is 0.2 percentage points per game minute. Floating borrowers receive the corresponding discount.

The two modules share the contract representation and price function in `terms.ts`. Fixed payments are discounted at a yield that moves by a tenth of the market change. Floating payments and their discount rate move together. Demand also affects quotes. The price approaches face value at maturity.

Use matching modules from the same version. Keep the previous package for games started with it. The version 2 UI uses the engine's draggable nodes, image sizing and Escape-only dismissal.

## Artwork

The Oil Refinery uses a 3×3 foundation with two exterior loading points. Its 18 construction frames raise the tanks and distillation towers inside a temporary lifting frame. Selling reverses the sequence. The damaged sprite has a ruptured tank and a broken secondary tower where the engine draws fire. Each frame has a matching shadow and house-color mask. The 60×48 sidebar portrait shows the same towers and copper return pipe.

The VERA20k contributors rendered the Bullion Vault, construction stages, damage and lift from an original Blender model. The 60×48 construction cameo uses a low-angle render of the same model, with scenery, highlights and lettering drawn on the pixel grid. The Treasury drawer and window use blue and red certificates with a gilt seal. The chart uses small stroke images for each direction and slope. The PNGs are runtime data in `data/Mods/BullionVault`. The project’s [contribution terms for code and data](../../CONTRIBUTING.md#license-terms-for-contributions) apply to these files under [GPLv3](../../LICENSE-GPL) with the [project’s additional terms](../../LEGAL.md#additional-terms). The player's installation supplies the surrounding buildings, terrain and fire effects.

Only Allied countries can build the bank. The Allied Construction Yard and radar prerequisites put it at tech level 3. The rules module checks for an Airforce Command HQ (GAAIRC or AMRADR) so captured Soviet or Yuri radar alone cannot unlock it. Capturing a completed bank still works.

The 3×3 bank has 750 HP and steel armour. The vault opens directly onto a worn concrete pad with clipped corners. The pad and its shadow appear throughout construction and remain in the damaged pose. The 240 × 200 building pictures use matched colour masks. The lock face and outer ring take the owner's colour during construction and in both building poses. A brass crossbar spans the centre of the lock. The second half of each animation holds shadows. The 25 construction poses use the same timing as the Allied Battle Lab under the default rules. The body has normal and damaged poses. The game draws two fires at the positions in `vault-art.ini`.

An accepted order can play one 90-frame lift trip. Orders at that bank during the trip share the animation, even if another player captures it. Each bank tracks its own lift. At half health or below the bank can still trade, but the lift stays parked for new orders. The lift picture covers only moving parts so the owner's colours remain visible.
