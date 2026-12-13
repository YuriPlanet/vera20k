# Campaign game speed

In the original game every campaign mission starts at Fast, and the in-game
menu hides Game Speed during one unless the game was started with
`-SPEEDCONTROL`. Even then, Restart and the next mission start at Fast again.

In VERA, press **Esc** and choose **Game Controls** to adjust **Game Speed**
during a campaign mission. Your choice takes effect when you leave Game
Controls, as in a skirmish.

## What it does

- A campaign you start from Single Player starts at Fast, as in the original
  game.
- Restart, the retry after a lost mission and the next mission keep the speed
  you were playing at.
- A campaign from a client folder's mission list starts at your Game Speed
  (`[Options] GameSpeed=`), one a launcher starts with a `-SPAWN` file at the
  speed the launcher gives, and a saved game at the speed it was saved at.
  Restart and the next mission then keep the speed you were playing at.
- Game Speed still hides once you are defeated, as in the original game.
- `-SPEEDCONTROL` is still accepted and changes nothing.
- Skirmish, online games and co-op campaigns set their speed as before.

## Code

`PreparedCampaignStartup::launch_options_at` in `src/app/match_bootstrap.rs`
carries the speed into Restart and the next mission, and
`input::in_game_options::on_open` in `src/app/input/in_game_options.rs` decides
when Game Controls shows Game Speed.
