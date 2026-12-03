# VERA20K Nintendo Switch player guide

[简体中文](README.md)

This unofficial port runs on Nintendo Switch consoles that can launch homebrew. It supports campaigns, skirmishes, audio, controller and touch input, and saves tied to the selected Switch user.

Download the latest package from [Gitee Releases](https://gitee.com/chumenzuoguai/vera20k-switch/releases). [GitHub Releases](https://github.com/Fisheatingcats/vera20k-switch/releases) lists versions uploaded there. Use the matching `.sha256` file to verify your download.

[Switch gameplay demonstration on Bilibili](https://www.bilibili.com/video/BV1NA1RzfEdJ/)

[Join the VERA20K-switch QQ group](https://qm.qq.com/q/o0czdiF3TG) (group **1132025619**, Chinese language).

## Download and install

| Method | File | How to launch |
| --- | --- | --- |
| Standalone NSP | `ver20k-Yuris-Revenge-v<version>.nsp` | Install the package with your usual NSP installer. Launch the game from HOME and choose a user. The NSP contains the client. |
| NRO with a HOME forwarder | `vera20k-client.nro` | Copy the NRO to `SD:/switch/vera20k/vera20k-client.nro`. Open it in hbmenu from Album, press `A` to reach the installation page, then press `A` to install the HOME icon. Launch the game from HOME. The forwarder loads the NRO from that fixed path. |

Both methods share title ID `0100F52556454000` and the selected user's saves. Choose one installation method. When using the forwarder, open the NRO from Album to install it and launch the full game from HOME.

## Copy your game files

Copy the files from your own **Red Alert 2: Yuri's Revenge** installation to `game/` at the root of the SD card. Place `ra2.mix` and `ra2md.mix` directly in that folder with lowercase names. Copy the language, patch and media archives too, such as `language.mix`, `langmd.mix`, `expandmd01.mix`, `theme.mix`, `thememd.mix`, `movies01.mix`, `movies02.mix` and `movmd03.mix`. If you have UTF-16LE `subtitle.txt` or `subtitlemd.txt` files, put them in the same folder. Retail game files are required separately.

```text
SD:/
├── game/
│   ├── ra2.mix
│   ├── ra2md.mix
│   ├── language.mix
│   ├── langmd.mix
│   └── other game files
└── switch/
    └── vera20k/
        └── vera20k-client.nro   (NRO and HOME forwarder method)
```

The client uses any existing `[paths] ra2_dir` setting in `SD:/switch/vera20k/config.toml` first. To restore the default, set `ra2_dir = "sdmc:/game"` or back up and move the old configuration file.

## Update and check the HOME menu version

- **Standalone NSP.** Close the game, install the newer NSP over your existing installation, and launch it again from HOME. The in-game updater only replaces the NRO on the SD card.
- **NRO with a HOME forwarder.** Close the game and replace `SD:/switch/vera20k/vera20k-client.nro`. Keep the filename. You can also use **Check for Updates** in the VERA options to download a newer NRO, then close and reopen the game. To install a repack of the same version, replace the NRO manually or reinstall the NSP, depending on your installation method.
- **HOME still shows an old version** such as `0.0.14`. HOME shows the installed forwarder's version, while the game shows the version of the running NRO. To update the HOME version after replacing the NRO, open the new NRO from Album and reinstall the forwarder. The installer checks the installed version and attempts to refresh what HOME displays. If it reports an error, check `SD:/switch/vera20k/client.last-error.txt`. You can also install the new standalone NSP over the existing title.

Keep the `game/` folder, configuration, and user saves when updating.

## Performance and clock speeds

This screenshot is from a test on a Switch console. The table lists the target clock speeds shown in the overlay.

| Component | Target clock speed |
| --- | ---: |
| CPU | 1683 MHz |
| GPU | 768 MHz |
| Memory | 1600 MHz |

![Switch performance overlay showing target clocks of 1683 MHz CPU, 768 MHz GPU, and 1600 MHz memory](../../docs/images/switch/clock-profile.jpg)

These settings describe the test hardware. Clock speeds and frame rate vary by console model, power mode, temperature, and match workload. The game runs at the console's default clocks.

## Logs and saves

- Configuration, logs, and replays are under `SD:/switch/vera20k/`. The main log is `logs/client.log`. Launch or installation errors go to `client.last-error.txt`.
- The game saves to the selected Switch user's system save data. When it first imports old `.bin` and `.sav` files from `SD:/switch/vera20k/saves/`, it keeps both the original files and any saves already in that user's account.

## Controls and frame rate

- Move the pointer with the left stick. Pan the camera with the right stick or a two-finger drag.
- D-pad Left selects the same type, Up deploys, Right orders Guard, and holding Down enters Planning Mode.
- A and B act as the left and right mouse buttons. X and Y toggle Sell and Repair. Hold L to speed up the pointer. R+A/B send Ctrl+left/right click. Enable right-click orders in Options to order with B. R+X/Y order Scatter or Guard. With units selected, use ZL+A/B/X/Y to assign groups 1–4 and ZR+A/B/X/Y to select them. Plus and Minus send Escape and F10. Press Plus to skip a cutscene.
- USB keyboards work in docked mode. A USB mouse also works in handheld mode. Selecting a text field opens the system keyboard.
- Matches display at up to 30 FPS by default. Enable **Options → Display → High Refresh Rate in Battle** to raise the limit to 60 FPS.

[Build and development notes (Chinese)](DEVELOPMENT.md)
