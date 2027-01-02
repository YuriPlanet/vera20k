# Third-Party Notices

## Orbital Earth Satellite Textures

The high-resolution equirectangular Earth maps in `public/assets/earth/` (`8k_day.webp`, `4k_clouds.webp`) — and the startup chooser launcher preview (`public/assets/chooser-launcher-planet.webp`) rendered over them — are adapted from **Solar System Scope** Earth textures, derived from NASA Visible Earth imagery (Blue Marble Next Generation):

- Source: https://www.solarsystemscope.com/textures/
- License: Creative Commons Attribution 4.0 International (CC BY 4.0) — https://creativecommons.org/licenses/by/4.0/

## Main Menu Music

The main menu playlist in `public/assets/audio/` loops two default tracks and includes two optional bonus tracks (enabled in Settings → Launcher):

1. **`claimed-by-the-void.mp3` — "Claimed by the Void"** by `vitalezzz`
   - Source: https://opengameart.org/content/claimed-by-the-void
   - License: Creative Commons Zero (CC0 1.0 Universal) — https://creativecommons.org/publicdomain/zero/1.0/

2. **`target-position.mp3` — "Target Position"** by Alexandr Zhelanov (https://soundcloud.com/alexandr-zhelanov)
   - Source: https://opengameart.org/content/target-position
   - License: Creative Commons Attribution 3.0 Unported (CC BY 3.0) — https://creativecommons.org/licenses/by/3.0/

3. **`circuits.mp3` — "Circuits"** by Alexander Nakarada (https://creatorchords.com)
   - Source: https://creatorchords.com/music/circuits/
   - License: Creative Commons Attribution 4.0 International (CC BY 4.0) — https://creativecommons.org/licenses/by/4.0/
   - Modifications: Re-encoded to 44.1 kHz 192 kbps MP3; embedded cover artwork removed.

4. **`anemo.mp3` — "Anemo"** by Alexander Nakarada (https://creatorchords.com)
   - Source: https://creatorchords.com/music/anemo/
   - License: Creative Commons Attribution 4.0 International (CC BY 4.0) — https://creativecommons.org/licenses/by/4.0/
   - Modifications: Re-encoded to 44.1 kHz 192 kbps MP3; embedded cover artwork removed.

## UI Interaction Sounds

The subtle UI button click sound (`public/assets/audio/ui/tick-feather.wav`) is adapted from **Kenney Interface Sounds** (`click_004.wav`):

- Attribution: Kenney (https://kenney.nl/)
- Source: https://kenney.nl/assets/interface-sounds
- License: Creative Commons Zero 1.0 Universal (CC0 1.0 Public Domain) — https://creativecommons.org/publicdomain/zero/1.0/

## Country & Faction Vector Flags

Inline national flag vector geometry in `src/features/flags.ts` is adapted from **flag-icons**:

- Author: Copyright (c) 2013 Panayiotis Lipiridis
- Source: https://github.com/lipis/flag-icons
- License: MIT License — https://opensource.org/licenses/MIT

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## VERA20K Original Launcher Artwork

The stylized default portrait (`public/assets/avatar.jpg`), the 20 additional commander avatars (`public/assets/avatars/*.jpg`, 21 portraits total including the default), the VERA Online cover artwork (`public/assets/vera-online-cover-{us,cn,de,th,vn}.webp`), the 4 stylized fallback terrain previews (`public/assets/maps/{desert,snow,urban,veralive}.webp`), the 6 campaign faction banners (`public/assets/campaign/factions/{allied,soviet,yuri,epsilon,foehn,neutral}.webp`), the 5 campaign theater backdrops (`public/assets/campaign/theaters/{urban,desert,snow,lunar,temperate}.webp`), and bespoke campaign mission artwork (`public/assets/campaign/missions/*.webp`) are original artwork created for the VERA20K desktop launcher and contain no Electronic Arts / Westwood retail game assets. VERA20K brand marks (`public/assets/title_logo.png` and `public/assets/vera-online-logo.png`) are subject to the branding and trademark terms in [../../LEGAL.md](../../LEGAL.md#vera20k-branding). The desktop launcher app icon (`public/assets/vera_icon.png` and `src-tauri/icons/*`) is a purple variant adapted from Electronic Arts' Red Alert 2 red-star emblem and is separate from VERA20K's own branding and original artwork (see [../../LEGAL.md](../../LEGAL.md#vera20ks-own-art)).

## Open-Source Libraries

- **Tauri v2** — MIT / Apache-2.0
- **Vite / Tailwind CSS / TypeScript** — MIT / Apache-2.0
- **serde / serde_json / dirs** — MIT / Apache-2.0
