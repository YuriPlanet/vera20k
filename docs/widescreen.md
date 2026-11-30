# Widescreen pictures

**Widescreen Menus** (off by default) lays out the menus and score pages for
windows wider than 4:3. Tick it in **Options → Enhancements & Debug**; it is
`[VERA] WideMainMenu=` in `VERA.INI`. They fit without any pictures: a page
then shows its original art, a blurred copy of it, or both. A mod can bring its
own pictures for them, and for the in-game menus and the Skirmish, LAN and
online loading screens. They only change what one player sees.

On the wide Skirmish page, **Switch Layout** moves the map preview between a
large one under the player rows and a small one in the right panel.
`VERA.INI` keeps the choice as `[VERA] SkirmishPanelMap=` (off by default: the
large map).

## Make a picture mod

Put the pictures in a `widescreen` folder in the mod's folder
([modding](modding.md)), alone or with the mod's other files:

```
Mods/
  My Widescreen Pictures/
    mod.ini
    widescreen/
      MenuBackground.png
      MenuBackground-MainMenu.png
      loading__ls800ustates.png
```

Players import the ZIP with **Options → Mods → Add Mod**, pick the mod in the
Mods menu, and tick **Widescreen Menus**.

When the selected mod has a `widescreen` folder, every wide picture comes from
it. Otherwise the pictures come from the settings folder, beside `VERA.INI`, so
players can use the same files with no mod, or with a mod that has no
`widescreen` folder. The two sets never mix. In the settings folder, put the
PNG files next to `VERA.INI`, not in a `widescreen` folder.

Use PNG files up to 4096 pixels on each side and 64 MB. Their transparency is
ignored. For a frame around the picture, 2432x1536 fits most pages at 16:9,
2568x1536 the in-game menus (at 1920x1080 with Zoom on Auto), and 2732x1536 the
loading screens.

## Names

Most menu pages look for their own `MenuBackground-<Page>.png`, then for
`MenuBackground.png`. `<Page>` is one of:

- `MainMenu`, `SinglePlayer`, `Campaign`, `LoadGame`, `Movies`, `MovieList`
- `Skirmish` (and VERA's game rooms), `ChooseMap`, `RandomMap`, `Setups`
- `Options` (and Keyboard and Mods)
- `LanLobby`, `RoomRandomMap`
- `OnlineLogin`, `OnlineLobby`, `OnlineOptions`, `OnlineQuickMatch`,
  `OnlineWait`

These use only their own picture, or keep their original art:

| Name | Where it shows |
| --- | --- |
| `MenuBackground-ScoreAllied.png`, `-ScoreSoviet.png`, `-ScoreYuri.png` | The Skirmish, LAN and online score |
| `MenuBackground-CampaignScoreAllied.png`, `-CampaignScoreSoviet.png`, `-CampaignScoreYuri.png` | The campaign and Cooperative scores |
| `MenuBackground-InGameAllied.png`, `-InGameSoviet.png`, `-InGameYuri.png` | The menus opened during a match |
| `loading__<art>.png` | The loading screen that draws `<art>.shp`: `loading__ls800ustates.png` for `ls800ustates.shp` |

The campaign scores and loading screens draw their art, map and text on top of
the picture, so keep the original art at full height in its middle.

A match reads its menus' picture as it starts. If you tick **Widescreen Menus**
during a match, the picture shows from the next one.

RA2 mode has its own names where its art differs. Campaign uses
`MenuBackground-Campaign_ra2.png`. The Soviet score looks for
`MenuBackground-ScoreSoviet_ra2.png` first, then `MenuBackground-ScoreSoviet.png`.
A loading screen uses only `loading__<art>_ra2.png`, because RA2's art has a
flag where Yuri's Revenge draws the map.

## Playing with others

Two players with the same mod can play together when only its PNG pictures
differ. But any selected mod, even one with only pictures, is a different game
from **No mod** ([playing with others](modding.md#playing-with-others)). Quick
Match needs **No mod**, and so does a match with players who have no mod
selected. For those, pick **No mod** and keep the pictures in the settings
folder.
