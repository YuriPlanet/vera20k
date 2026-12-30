# Multiplayer behavior and ownership

Windows, macOS and Linux builds provide LAN and online multiplayer through
the normal game menus; Android builds play LAN ([Android](android.md#lan-play-on-android)),
and the browser's network package plays online and, built with `--lan`, LAN with other
browsers only ([browser networking](wasm-net.md#lan-wasm-lan)).
Both paths use the existing
owners for session setup, synchronized commands, reliable UDP delivery, frame
pacing, checksums, disconnects, results and rematches.

Legacy IPX sockets and the IPX protocol are excluded. Shared behavior in
IPX-named classes remains relevant. Retail's Network menu constructs the IPX
interface (`52E3D2`); VERA uses dual-family UDP for this LAN entry point. That
replacement, with IPv4 limited broadcast on port 1234 for automatic discovery
and IPv4 or IPv6 for gameplay and Direct Connect, is an explicit transport adaptation.
Online play uses the Cloudflare HTTPS lobby and authenticated UDP gameplay relays;
the lobby gives each match a relay near its players, or spreads it over several
relays when they are far apart. Relay admission handles client source-address changes;
the relay orders modern online commands while clients retain simulation authority. Matches are between
VERA20k clients; legacy IPX and gamemd wire compatibility are not supported.

## Current production path

The Network menu enters the LAN lobby. The physical service handles discovery,
join, options, roster, readiness and GO, then transfers the same socket pair into
the running match. For online play, choose Internet, then Play as Guest, which
plays under a generated `GuestNNNNN` name without an account, or Sign In and Play,
which opens the account page: sign in there, or create an account, reset its
password or delete it ([Accounts](lobby-protocol.md#accounts)). Players then create
or join a game. A host can select Easy, Normal or Hard AI from an open player slot in
Battle or Free For All.

**Direct Connect** is a third button on the LAN lobby's right panel. It opens an
address box whose text is passed to the OS resolver as typed: an IPv4 or IPv6
address (an IPv6 link-local address needs a scope or zone id such as
`fe80::1%3`), a hostname, or either with an explicit port (default port 1234;
IPv6 literals with a port use brackets, such as `[2001:db8::1]:1234`, and an
unbracketed colon-separated IPv6 string is read as one address with the default
port). The result must identify a single host with a nonzero port. Confirming sends a
unicast join request straight to the resolved endpoint, skipping broadcast
discovery; the normal join timeout, denial and cancellation paths still apply.
A hostname with both A and AAAA records keeps the IPv4 preference; an
AAAA-only hostname resolves to IPv6. Automatic LAN discovery still uses IPv4
broadcast, so use Direct Connect for IPv6. All guests in a room must use
the same address family because they send game traffic directly to each
other. For link-local play, use the interface number on your own computer.

In Skirmish or as host of an online room, **Choose Map → Online Maps** shows
the website's categories on native builds. Skirmish fetches the library only
when you select Online Maps. Choose **Use Map**, then **Download** to save
a map without signing in. A standard installation lists saved maps for offline
play. Imported clients use their own map lists on restart.
The optional [category feed](lobby-protocol.md#map-library) only filters the picker. Mixed rooms, releases without category support and
rollbacks use the existing room map selection and transfer messages.

The HTTPS service supplies match-specific relay credentials before the same loading
and command handoff. Both paths transfer selected authored maps or generated
seed/preview data and verify build, rules and effective-map agreement before start.
A slow map upload or download can stay in flight while a host changes settings
and guests receive room events. Changing the selected map discards its queued
work. Desktop games use a separate thread to verify upload bytes, read the map
cache and install downloaded files. Browser games can poll the room during a map
fetch. Local file processing shares the browser thread. Both apply upload
acknowledgments against the current event cursor.
The map and lobby messages are unchanged. Older clients in a compatible room, or
a client rollback, keep their previous scheduling and can pause on a slow chunk.
A room's map name is a logical name (`map::source::is_logical_name`): a game refuses one
with a drive, a root, a `.` or `..` part, or a part Windows reads as a device, such as
`CON` or `COM1`. Refusing the device part changes no packets: an older build still admits
such a name, and a rollback admits it again.
Games with two or more human players number their objects from one agreed start, so
a player whose game already ran the random-map dialog or an earlier match numbers
them as one just opened does; nothing new is exchanged, and older builds are
refused by the [build check](#build-check).
Fresh LAN and online matches also initialize local trigger variables from the
incoming map only. Unassigned values cannot carry over from a player's previous
match, including on generated maps with no local assignments. This includes a
co-op campaign's next mission and a retried mission, where the original game keeps
the previous mission's unassigned locals. Network replay and rejoin are unchanged:
each runs in a newly started game, so it never had an earlier match to carry from.
Watching loads in the running game, so a watcher who played an earlier match no
longer carries its locals either. Loading a save keeps its saved variables. Offline skirmish and campaign loads retain
the original game's local variable carryover. This changes no packets: mixed builds
are refused by the existing build check, and a rollback restores the earlier
carryover behavior.

Authored LAN and online campaign stages take omitted `[SpecialFlags]` keys from
shared scenario defaults. A player's previous match can supply those defaults in
an offline campaign. Replays initialize ore queues with the flags recorded at
match start. The existing [build check](#build-check) covers mixed versions.

Each new LAN or online match also rebuilds mutable Rules from the frozen startup
sources and the room's current options. This includes the country/color choices
shown before loading and the Rules used for random-map agreement and generation.
A previous map's scalars or extra Types cannot become defaults for the next room.
Offline loads keep the original retaining reset. No packet changes are required;
mixed builds use the existing refusal, and a rollback restores the earlier retention.

Whether Ares plays in a match is decided from that same data: the rules, mode
and map, whether the selected mod loads `ares.mix`, and the player's
[Ares setting](ares.md#the-ares-setting), which the rules agreement covers where it
decides which game opens and a match's start where it decides whether Ares plays
([below](#room-rules)). With
**No mod** selected and the setting on Auto, the installation's `ares.mix` is ignored and
the game keeps the original archive order and INI readers. A selected mod
can load its own `ares.mix` or use the installation's copy; that game's INIs and
rules are read the Ares way. Without it Ares plays only
from Ares keys in the rules, mode or map, read the stock way ([Ares](ares.md)).
A game loading `ares.mix` adds one byte to the rules digest, so its digest differs
from the same files read without it; a game without it adds nothing.
Players on one build reach the same answer. Older builds, including those that
load an installed `ares.mix` with No mod selected, are refused by the existing
build check. A rollback restores that build's earlier selection and INI reading.
Ares needs no build feature; the retired `ares` feature's `false` is kept only in the
replay and save rules hash (`RuleSet::simulation_config_hash`).
Whether Phobos plays is decided from the same rules, mode and map
([the Phobos switch](phobos.md#the-phobos-switch)); the rules parts name the answer
and the player's launch setting (`settings.phobos`, `settings.ini.VERA.Phobos`), so
two games of one build either agree or are refused for their rules. Older builds
are refused by the build check.

Online rooms use a maintainer-published gameplay INI release. Everyone,
including the host, loads the lobby's pinned version and SHA-256 before Start.
A matching retail installation supplies the files locally. Cloudflare serves
the official snapshot to games that need it. Starting credits, game speed
and the selected map remain room settings. Maps can override gameplay values
after the official base is loaded. The effective map digest also has to agree.
See [Official online rulesets](lobby-protocol.md#official-online-rulesets).

Custom LAN rooms instead load a snapshot of the host's Rules, Art, match AI,
mode and applicable LANGRULE INIs. Resolved INI dependencies travel with the
snapshot. Other included resources must match locally. Required game and mod
assets still have to be installed. The game restores local INIs when leaving.
Direct launcher sessions and authored LAN campaigns retain their own selection.

Phobos `[$Include]` dependencies travel the same way in every build, and a
`$Inherits=` expansion enters the snapshot's effective digest. A released build
that expanded neither computes a different digest from the same mod, so a mixed
room refuses Start as a rules difference, and a rollback plays that build's own
expansion. Retail data carries neither key, so a retail room is unchanged.

A recording of a room match keeps its verified INI snapshot, compressed, in
the replay startup. Playback verifies and binds it before loading the map,
including on an offline installation whose personal files have been restored.
The recording also retains the official release pin for an online match.
Recordings made before room INI sharing keep their original startup behavior.

The rules agreement is one digest of the process's rules sources
(`ProcessAssets::multiplayer_rules_digest`). With **No mod** selected, the
optional `langrule.ini` is neither loaded nor included in agreement or changed-file
checks, even when it comes from a language archive. Selected mods retain that
layer and compare it. Translated `.csf` text still loads. Mixed builds are refused
by the existing build check; a rollback restores that build's LANGRULE selection.
The agreement also covers each theater's INI (`map::theater::theater_ini_names`: the file
[`TheaterSuffix`](ini-roots.md) selects, else the stock name such as `snowmd.ini`),
whose tilesets decide each cell's land and height. With a mod in use it is the INI the
theater loader reads, and the agreement also covers the theater tiles the
game folder changes (`map::theater::changed_tiles`, found once per process): by name and
content, each tile file a theater reads whose bytes differ from the ones a retail install
reads, variants included, since map loading picks each cell's variant by how many its tile
has. A theater MIX that takes a retail one's place counts even if it does not open.
The original game (**No mod**) agrees on the theater INIs a retail install ships and
leaves its folder's terrain files, such as a tile pack in `expandmd06.mix`, out of the
agreement. A network match, the random map made for a room and a replay of either read
the original theater INI, tiles and tile palette whatever the game folder holds
(`map::theater::TerrainFiles::Original`), when every tile the map names exists among
them (`loading::init::load_match_theater`), so players whose terrain files differ load
one world. A match whose map names another tile reads the game folder's terrain, and its
start agreement then names those files (`ProcessAssets::match_terrain_digest`): players
whose terrain files differ are refused at that start, each game naming the terrain files
it read, and not before. Skirmish and campaign read the game folder's terrain as before.
A game from before this rule is another version and is refused by the build check first;
a rollback compares the terrain files as that build did.
Online matches read the AI INI in the official release, including when a
computer is seated. For a LAN snapshot the host selects the AI file its match
would play. In unmodified Yuri's Revenge with no computer that is the retail
AI file. With a computer or a selected mod the host supplies its game-folder AI.
A new roster is checked again. Skirmish, local campaign and launcher sessions
continue to use their existing AI selection.

With a
mod in use ([modding guide](modding.md#the-mods-folder)) it also covers every file in the mod's
folder but `mod.ini`, `veraui.ini` and `mod-files.txt`, by path and content. For a room snapshot, its shared INIs are compared through that snapshot. Players whose remaining mod files differ are
refused as on any rules difference. A file that only shows, plays or tells one player
something is left out by the ending of its name (`mod_files::SHOWN_KINDS`): text tables
(`.csf`), fonts (`.fnt`), movies (`.bik`, `.vqa`), pictures only screens draw (`.pcx`, `.png`,
`.jpg`, `.jpeg`, `.bmp`, `.gif`, `.ico`, `mouse.sha`) and documents (`.txt`, `.md`, `.pdf`, `.rtf`,
`.htm`, `.html`, `.url`, `.log`). The simulation side reads no file of these kinds, and a
Rules, Art, AI or mode INI or a map that includes one is compared as it was read, so players
of one mod with another translation or other screens play together. A sound, EVA or theme
INI that includes one is no longer compared with it, as those INIs are not without a mod.
Sounds, music and palettes still count: the
sound, EVA and theme lists number what a map's triggers name, a theme counts only while
its WAV is there, and whether a palette loads decides a building's death animation. So
does every archive, which can hold any file whatever it is named for. Nothing new is
exchanged: a game from before this is another build and is refused by the build check
first, and a rollback compares those files again. The effective declarations from `mod.ini` that
select what a match plays and the modes and maps a game offers also take part in this
agreement: the Rules, Art, AI, mode roster and map catalog files
(`IniRoots::agreed_files`), every archive name and the Ares requirement. Its display
metadata does not, and neither do the names of the sound, EVA, theme, campaign, mission
and map-selection files, in `mod.ini` or in VERA.INI's `[INI]`: they name what a game
plays aloud or shows, and two games that differ only in those names play together. An
archive name stays whatever the archive is for, since it mounts into the search order
and can supply any file. A classic RA2 folder mod's detected rules, art, AI, mode and
archive names use these same agreement fields. A rollback uses the older build's file selection.
These choices are frozen at startup and reused when the asset manager is rebuilt.
For [mods distributed in parts](modding.md#mods-distributed-in-parts), the check
compares the assembled files. ZIPs and extracted folders with the same files
and loading declarations give the same agreement.
No packet fields change: released builds still meet the existing build check, a mixed
room cannot start, and a rollback uses that build's loading rules and agreement.
A mod that adds INI files to every map
([modding guide](modding.md#add-to-every-map), `app::mod_additions`) also adds those files
as the game read them for its matches, once per start, so a player whose file changed
after that is refused rather than playing different maps; older builds are refused by
the build check, and a rollback plays them as an ordinary mod's files. The files are read once, starting when the player
opens Network or Internet, and nothing more is exchanged. A game from before the mod
files, the theater INIs or their tiles were compared is another version and is
refused by the build check first; a rollback returns to the earlier digest for everyone
on that build. Quick Match checks the parts of an installation that the official
release does not supply. Loose Rules, Art, AI and stock mode edits, including
personal filenames configured for those three roots, can be replaced by the
official files. An active mod, incompatible engine extensions, a different
mode/map catalog or theater suffix, or an independently changed archive can
still prevent queueing. The first reason is shown before the search
(`agreement::online_original_game_changes`). Each INI the join's
rules hash reads is held against the CRC of Yuri's Revenge with patch 1.001
(`NativeIniCrcs::not_original`), and one that differs though no game-folder file changes
it (nor, for a mode INI, the mode roster that names it) comes from a retail archive
(`retail_sources::original_files`): a Rules root from
`ra2md.mix`'s `localmd.mix` means patch 1.001 is missing (`VERA:QuickMatchUnpatched`),
and any other names its archive, such as `expandmd01.mix`, as holding other rules
(`VERA:QuickMatchEditedFiles`). Neither is looked for with a mod, RA2 Mode, other INI
roots or the Ares reader, whose hashes are not the original game's anyway. Terrain files
in the game folder do not count: Quick Match's matches read the original terrain (above). Personal
rules, Terrain Deformation, the Superweapon Limit, the Building Production Queue
and Fix Original Gameplay Bugs need nothing: Quick Match's room has no
[room rules](#room-rules), so its match plays without them. A difference none of
these catches still meets the guest's admission: after `WOL:MatchErrorJoiningGame` its
status page says the games differ (`VERA:MatchStartMismatch`), the log records both
hashes, and the search goes on after the stage timeout; the host only times out. This
adds nothing to what game, lobby and relay exchange.

Every game names its version and build when it signs in (`Vera-Version` and `Vera-Build`,
docs/en/lobby-protocol.md "Sign-in headers"); the browser's sends every sign-in header the
desktop's does but federation (`live_service::http::sign_in_headers`). The lobby compares
two games' builds when both name one, else their versions. Two games that both name a
build therefore see no room or match to watch from another build, and Quick Match does
not pair them, where the start would be refused. Where one names no build, such as a
released game, which names only its version in its User-Agent, their versions decide as
before, and two builds of one version can still meet and be refused at the start. A
lobby that does not read the headers ignores them, and a rollback of game or lobby
compares versions again. The browser gateway must forward them: an older one
refuses them at its CORS check, failing a newer browser package's sign-in, so the
gateway ships first.

The lobby lists only rooms of the player's own version, and the matchbot pairs only
equal versions, so a game the lobby calls old asks its player to update. A 426 at
sign-in, the first 426 to a signed-in request (`Outdated`) and the lobby's
new-release line (phrase `NewRelease`) make the desktop updater check again, and a
newer release is offered at the next idle main menu, even a version the player
skipped (`app::updater::lobby_outdated`). Every text that points to a download
names vera20k.org (`web_link::DOWNLOAD_PAGE`), but a release signed by a new key
still points to the GitHub releases. Nothing exchanged changes: a released game
shows only the text with its link, and a rollback does the same.

A game on the newest release's version can still be another build, such as a dev build
or one built from source. latest.json names the release's own `build`, read from the
`Multiplayer build:` line its program logs at start-up (`src/entry.rs`,
`.github/release/downloads.md`). A game of that version whose sign-in names another
build hears that it is not the release (phrase `NotRelease`), and when a player joins a
room on another build of the room's version, the room's line names whose game is not
the release (`ReleaseMismatch`, `HostReleaseMismatch`) or says that the builds differ
(`BuildMismatch`), without the build hashes ([lobby protocol](lobby-protocol.md)). They
are chat lines: a released game without the keys shows the lobby's English text, a
lobby rollback names the builds again, and a latest.json without `build`, from a
release before it or a rollback to one, leaves `BuildMismatch` alone.

A relay deploy reaches every version the lobby admits, from `OLDEST_ADMITTED` in
`tools/relay_compat.py` on. Before a relay change merges, the Relay compatibility
workflow plays a client built on the relay protocol crate of each of those releases,
and of the newest dev build, against it. A change that breaks one of them raises that
floor, so the lobby refuses the release at sign-in with 426 instead of its matches
ending under it.

When an online start fails, each player's game says whose side failed and logs why.
If the lobby announces a match whose start this game cannot accept (for example,
its map or rules differ), the game finishes that specific pending match. Its
player sees the local reason, and the lobby tells the others the start was
cancelled. An older game that refuses locally still leaves everyone waiting for
the admission timeout. No packets or lobby changes are needed.
Once the lobby has begun the match, a game that cannot start, load or install it ends
the start for everybody within seconds, and so does a desktop game that its player closes
while it loads or waits for the others. Such a game tells the others over the relay at once,
several times, and leaves the relay a quarter of a second later
(`LanUdpTransport::abandon_start`). They stop loading, or keep the message until they do
load, go back to the lobby with "The match was canceled…" and report `start_cancelled`.
A launched game that still loads has no lobby to go back to: it shows that line in a box,
and tells the lobby and closes after the OK, or after 15 seconds without one. It waits
with both because a room opens again once every player's game has finished. A player who
has loaded and waits at the start reads why in the match's own box, which stays until the
OK. With three or more players the start ends for all of them too: the others do not start
one player short. If they have already begun without that player, whose slow PC still
loads, a failed load or a close ends only that player's own place, but another slow PC that
also still loads stops loading as well. Everyone can start or join
another match without signing in again, except a player whose relay admission failed
after the lobby had begun the match (below). The next match waits until the last one is
left, normally well under a second and at most
five. A slow load that goes on is no failure and ends nothing. A game that lost its
graphics device keeps its place. One that was coming back to a match gives up only its own
place, once it closes: because its player closed that second load, or because the load
failed. Nobody could return then, as the lobby has its `finish`. Only the relay hears of it,
so a slow PC that still loads a running match goes on. If the match has not begun and the
relay has not given this player up, it calls the start off: who waits at the start hears it
at once, and who is still on the loading screen hears it when that wait for the others ends,
up to two minutes after the last progress of any player. If the relay has already given
this player up, the others begin without them. The relay's limits below remain for a game
that crashes or is killed while it loads, for a closed browser tab and for matches between
older games.
A start whose 60-second relay admission runs out tells a player whose `relay_ready` the
lobby took that another player's game could not reach the game server, a player whose
relay answered but whose `relay_ready` the lobby never took that the lobby is busy or not
responding, and a player whose relay never answered that their own game could not reach
it and that a firewall may block UDP; one that runs out in the latency check after it says
a player's game could not finish checking its connection. The lobby's `start_rejected`
reasons (a player left, cancelled, could not reach the relay or could not finish the
latency check) show as their own lines ([lobby protocol](lobby-protocol.md)); any other
reason keeps the general line. A start that times out connecting also names, in
`start_rejected`'s optional `phrases`, the players whose games never sent `relay_ready`,
so every player reads the same names after their line. Released games
read only `message` and show their earlier line, and a lobby rolled back to before this
sends no names, so current games show their own line alone. Nothing else new travels.

A start that fails in a VERA Online room ends in that room: everyone still there stays
signed in and reads the line in the room's chat. The lobby gives the room a new revision,
so each game sends its map status and Ready again, as after any settings change, and the
host can press Start again. The original game leaves the room and signs out here. What
the start drew for the Random picks (country, colour, start position) goes back to Random,
and the host's game publishes its options once more to say so. A game whose own deadline
passes before the lobby's `start_rejected` arrives also finishes the pending match, and
sends nothing for the room but a leave until the lobby has ended that start.

Two failed starts still leave their room, and keep their line for the chat the player
lands in next. A Quick Match start returns to the online lobby, still signed in. A game
whose match the lobby began without it finishes that match for itself, leaves and signs
out, since its room is closed until the match ends.

In network games, the trigger actions that only play audio (19, 20, 21, 98 and 99)
keep the map's sound, EVA or theme name, or its numeric sound slot, until the local
audio owner resolves it; offline games still resolve it when the map loads. A player
whose sound, EVA or music catalog lacks that entry therefore starts with the same
world as the others, and an object's action-99 custom sound keeps the same schedule.
That cue is silent for that player. On an action-99 object it also stops the object's
previous custom sound. The original game does the same for a missing slot, but for a
name that player's catalog lacks it lets the previous sound play out.
Other actions that use an audio-catalog ordinal as a number (such as a timer with a
sound-name parameter) still retain and hash that number, so real gameplay
differences are refused. This changes no messages: older builds are
refused by the existing build check. Saved custom sound references use a new automatic
snapshot layout; older layouts are refused. A rollback uses its earlier audio resolution
and save layout.

The modern online lobby shows the room title, its published team format and
the map name, separated by ` - `. A running match uses the teams it started
with. For example, two teams of four on Heck Freezes Over can appear as
`Friday Night - 4v4 - Heck Freezes Over`. While the host is still seating
players, the format can read “Teams forming”. A room's capacity includes
spectators, so it cannot determine team size. Hovering or selecting a row
shows its details below the scrollable list. They distinguish seated
spectators from people watching through the relay. Large lineups keep the
full matchup in the title and show the number of teams in the details. See the [lobby protocol](lobby-protocol.md#room-list-summaries).

The online lobby asks for its game list, and the matches to watch with it, every
5 seconds while it is the front window, so a game someone creates shows up within
that; gamemd's lobby asked every 30 (`SetTimer(0, 30000)`). Refresh still asks at
once, and the lobbies list keeps its 53 seconds. A lobby that stops answering the list
says so once until a list arrives again. No request or reply changes: an older
game keeps asking every 30 seconds, and a rollback restores that.
The watch list keeps its last rows when a refresh fails. The lobby chat says once
that the watch list could not refresh, and again when a watch-list refresh
succeeds. A room-list reply cannot clear that warning. A lobby from before
watching still answers 404 and leaves an empty watch list. Older games
keep their previous refresh messages.

The game list also shows the matches in play on the player's version that they may
not watch, greyed and tagged Running, with a lock for a room with a password and never
who plays. They come with the matches to watch (`running`,
[Watching](lobby-protocol.md#watching)). Released games ignore them, and a lobby from
before them sends none, so the list shows what it did before.

Join on such a match waits for its room, so that a new game can start soon after it:
the row is tagged Queued, the chat says so, and the player stays in the lobby. When the
match ends and its room opens again, the game list shows the room by the `id` the match
named (`room_id`), and the game joins it as Join on its row would, so the room must
still admit the player (version, rules, a free seat, its password); if it does not,
the chat names the room and says why. The join waits until the lobby page takes input,
as Join does: not while it slides out or a popup, page or box is over it. A Quick Match
or Quick Co-op names no room: its players never go back to it. The wait ends on Join
on the row again, on joining or creating another game, on watching a match, on leaving
the custom game list (Back, Quick Match, the Buddy List), and, with a line in the chat,
when the room has been in neither list for two minutes (a starting match is in neither
for up to one). Only `room_id` on each match is new; each
room's `id` was sent before. A released game ignores both, a lobby from before
`room_id` names no room and the game says its match can't be watched, and the room the
game joins sees an ordinary join.

The online lobby's Options page has a Translate Chat Into list: Off, or one of 14
languages, saved as `[VERA] TranslateChat=`, and under it a Translate in Matches box, on
by default and saved as `[VERA] TranslateMatches=`. With a language chosen, other
players' chat in the lobby, game rooms, private messages and, with the box ticked,
matches is sent to the lobby's translation service when it needs it: for a Latin-script
language a line with any letter outside it, for any other language a line with none of
its letters. A reader whose script another listed language shares, English readers
excepted, also sends the lines in that script, since they may be another language. The
lobby's own lines that VERA shows from their phrases in the chosen language are not sent.
The original stays; its translation follows as a line from the same sender marked `»`,
without the service's bracketed note naming the source language, unless it only repeats
the original, the service says it was already in the chosen language, or the player chose
another language while it was asked.

The app services reliable messages and intermediate progress while loading, and
continues servicing transport during frame waits. Gameplay uses the same
OutList/DoList owners as offline play; the transport does not own a second
simulation command queue.

Online games admitted with exactly one human use local command scheduling: commands
run at the next dispatch opportunity without a multiplayer lead-time buffer. The
first simulation frame still primes the existing network queue. Game-speed and CPU
timing continue through the same timing owner. Games originally admitted with
multiple human sources, including observers, retain synchronized scheduling even
after other players leave. AI players never acquire network identities. One
exception: one person who watches AI play in a room others may watch plays through
the relay, so that its match can be watched. The lobby marks that match's
certificate (`OrderingCertificate::ordered_alone`, [Watching](#watching)), and the
relay orders a one-source match only with that mark.

Online matches with two or more human sources, or one the lobby marked, use a
lobby-certified relay clock
and one immutable relay command stream. Every originally admitted client that
finishes loading must agree to the initial world, its build, its rules
(`agreement::local`) and what its simulation reads from its picture and model files
(`RuleSet::file_inputs_hash`) before it starts. Three or more
players do not wait for one whose game is silent for 60 seconds while it loads, or
still loads 3 minutes after the first client was ready: the others start without
them. That player keeps their seat and units, as one does who drops out later, and
can still join (relay README "Missing players"); the native loading timeout leaves
both to the relay. A match spread over several relays is cancelled instead.
At each relay, a loading player's Ready must agree with the first player's
initial world and signed match settings, including pacing. Only certificate
expiry may change on renewal. If these checks fail, or ready players on
different relays report different worlds, the relay refuses the start for
everyone at once with the existing agreement-mismatch error.
The other relays of such a match cancel through the coordinator, so their
players may see an ordinary cancellation. A relay whose players have not sent
Ready is still loading, not a mismatch. The refusal remains available to retries
after the empty match journal is removed. No client or relay packet changes.
Games from 0.2.9 name the start mismatch; 0.2.7 and 0.2.8, the oldest the lobby
admits, show a connection failure. Every relay is deployed and rolled back at
once (`services/relay/README.md`). A rolled-back relay again refuses only the
later player's Ready: the others wait until that player leaves, which cancels
the start, or for up to 3 minutes, then start without it (a match on several
relays is cancelled instead).
Deploying the relay change is separate from publishing a new game build.
On one relay, a multiplayer start needs at least two remaining sources.
If one of the final two stops sending for 60 seconds or never finishes
loading within the relay's three-minute limit, the relay cancels the start.
The single-source mode for watching AI is unaffected.
Before the clock is scheduled, a player missing ordering status for three
seconds retries the relay handshake. After a minute spent listening without
status the game reports a connection failure. In a match that keeps the
player's seat (three or more players on one relay), time without any contact
with the relay does not count: the loaded game shows Reconnecting and waits as
it does during play, until the connection is back, the player quits or ten
minutes have passed. It also enters such a match when the relay is out of reach
as it finishes loading, which otherwise refuses the start. An older game gives
up at either point. Status replies keep the wait open for a slow loader.
Rejoining and playing keep their existing recovery windows.
A relay keeps a startup closed for 24 hours after it was cancelled before any Ready
reached that relay, or after the relay cleaned up its match, even once its room is
gone: a player who arrives later gets the cancelled-start message (0.2.7 and 0.2.8,
a game server failure) instead of starting alone. While that room remains, each
relay of a match on several relays tells the others the startup is cancelled; once
it is gone, another relay whose players arrive later cancels at its 3-minute
loading limit.
Relays of one match must also speak one relay-to-relay link version: a relay
that hears another version cancels the startup at once, and one too old to know
this cancels at its loading limit, so players get the cancelled-start message
instead of a frozen match. Game and lobby traffic do not change.
The build and rules ride in the same 32-byte start identity the relay already
compares (`StartupAgreement`), and a match that never started reports them as its
`build` and `rules` start parts. A lobby room refused another build or other rules
before its start, so only a launcher's relay match (`tools/spawn`) meets the new
refusal: one whose players run other builds or rules, which used to start and could
desync later, is now refused at its start like a different world, a released game
facing this one included. Its box (`VERA:MatchStartMismatch`) names the version and
files and, for a launcher's match, Terrain Deformation and the Superweapon Limit.
Players of one build agree as before, also after a rollback, and nothing new is
exchanged.
The `asset_files` part of the start identity compares values the simulation reads
from graphics files (`RuleSet::file_inputs_hash`). LAN and relay matches reject
a mismatch at startup. Players on builds that calculate different digests must
use matching builds. The packet layout and the 32-byte identity stay the same.

Animation lengths can change construction and sale times, deployment, firing
delays, resource growth and the lifetime of rubble. The check includes a unit's
`DeployingAnim=` and `DeployingAnims=`, the regular `ActiveAnim` and `SpecialAnim`
slots and their variants on buildings with `IsAnimDelayedFire=yes`, both Psychic
Dominator animations, Lightning Storm clouds, and the Ares `Lightning.Clouds=`,
`Lightning.Bolts=` and `Lightning.Debris=` lists. The first bolt's image height
sets the cloud elevation unless a nonnegative `Lightning.CloudHeight` overrides it.

Other inputs include whether the main voxel loads, its first limb's dimensions
for shot origins, the frame-size class used for smudges and the presence of an
Ares particle's AlphaImage. Cosmetic packs remain compatible when they preserve
these values, even if pixels, palettes or file locations differ.

A refused game is not told which part differed, so its box names what its
own folder changes: before the changed game files, every game-folder file whose
picture or model gives the number another value than the copy a retail install reads,
or one a retail install lacks (`RuleSet::file_input_folder_files`; each binder holds
the file it reads against that copy, `retail_sources::FolderFiles`). A file that only
redraws is not named, nor one from the shipped archives, and a selected mod's own files
are left out, as the rules digest compares them with the mod
(`agreement::match_picture_files`). The box names three files and the log all of them.
A launcher's match that names such a file does not point at the launcher, whose rules
parts leave those files out. On LAN the refusal keeps the native text without this
list. Nothing new is exchanged and the identity stays 32 bytes.

A player with a picture and model art pack ([picture and model art](picture-model-art.md):
an Art INI that only adds `Picture=`, `PictureSize=`, `CameoPicture=`, `AltCameoPicture=`,
`Model=`, `ModelSize=` and `ModelVoxels=`, and sections of only those; theater INIs that only
add `PictureFileName=`; PNG, WebP, glTF and Opus files, with the SHPs, VXLs and sounds they
replace possibly gone) plays with retail players. Every agreement on those INIs leaves the
keys out, and a section they leave empty (`retail_sources::vera_drawing_keys`): the Art
digest and the theater INIs' in the rules digest and its parts, the start's terrain
digest, the room door's ARTMD CRC (`art_data::art_native_crc`, compared on LAN and in
`ex_info` as before), and the changed game files Quick Match and a refused start name. An
INI holding none of them, every retail one, gives the same digests and CRC as before, so
retail games and rooms are unchanged. A section of only those keys is none to the
simulation, as a missing one, and an art pack's INI that differs in anything else is
changed as before. What the simulation reads from the pack's files rides in the start's
`asset_files` part (`RuleSet::file_inputs_hash`) as facts, whatever file gave them: Buildup,
rubble, ore-tree and animation frame counts and bounds, a scorching or cratering
animation's middle frame size class (a picture's middle frame measured by the rectangle
it draws, as an SHP frame stores it), which main voxel models load and their tilt half
sizes (`ModelVoxels=X,Y` gives a VXL's own, so a model pack keeps the VXL's tilt without
the VXL), and which overlays without a CellAnim have an image. Each fold is the fact
itself, whether an SHP, a VXL, a picture or a model gave it, and never asks whether the
retail file is there, so a pack that removes the SHPs and VXLs its pictures and models
replace from repacked archives folds as the original when its facts are the original's.
A pack whose files give the original's facts starts with retail players; one whose facts
differ (a picture that cannot be read included) is refused at the start with the
start-mismatch box, which names its picture or model files, and never desyncs. This
changed the number every game folds, retail's too, which only players of one build
compare; the rules digest, the room door and saves' and replays' rules hash
(`RuleSet::simulation_config_hash`) are unchanged. A game before this rule counted those keys: its pack
players were refused at the door or by the rules digest; it is another version, which
the build check refuses first, and a rollback returns to that. Nothing new is exchanged.

A snow map with `[Map] VeraIce=yes` uses the original Yuri's Revenge snow
terrain and VERA's installed ice pack. The map agreement covers the switch, the
painted cells and the map's weights. Both loose `Terrain` files enter the
multiplayer build identity. Each game checks their lengths and SHA-256 against
that build before using them. An incomplete or changed pack stops the ice map
from loading and tells the player to restore the installed files. Ice Lake uses the same map identity and transfer
as any authored map. A mixed-build room follows the existing build check.
A game from before this is another build, which the build check refuses first; a
rollback starts such games together again.
At each deadline, missing input is empty; a command joins the next unsealed
frame. The sender also waits for that commit.
Each relay seals at most 32 batches of its own players into a frame
(`MAX_FRAME_BATCHES`), and a federated match's frame merges those of up to six
relays (`MAX_FEDERATED_RELAYS`); a game takes every record such a frame can hold.
Earlier games end the match on a frame of more than 4,096 records (`QueueFull`),
what 32 full batches hold. Raising either limit in the relays ends busy matches
that way for the games built before it, so it raises `OLDEST_ADMITTED` too.
Frames use the existing Event codec and simulation queues, with a fresh compression
cache per self-contained batch. Batches travel in plain text: the relay can read
them, and only the per-hop MAC authenticates them. A batch's Event packet header
is not sent; each client rebuilds it from the batch's source and frame. A batch
that does not decode, or whose House is not its source's, makes its sender leave
at that frame on every client, as if by Leave; the rest of its stream is ignored.
Online and on LAN, every client also drops a received order for an object, wall or
bomb that another House owns, and a plan's dispatch (MEGAMISSION planning flag 2),
which each client's planner adds itself and never sends; gamemd trusts both.
No packet changes: older builds are refused by the build check, and a rollback
admits these orders again.

Redundancy follows each player's measured link
(`services/relay/adaptive-transport/spec.md`). One merged UPLINK request carries
unacknowledged batches, the receive watermark, the per-hop receipt feedback,
checksums and pace. The relay pushes each turn packed, with the reader's
unacknowledged records piggybacked into the space the turn leaves. A good link
sends each batch and turn once. A lossy link also gets 16 ms uplink copies and
8 ms downlink repeats; a jittery link gets only the downlink repeats. A congested
link gets neither, and a silent one only probes. Losses that the receipt feedback
shows are retransmitted by the relay; a lasting gap falls back to the existing
replay reader. Clients and relay ship together: older clients are not supported.

Every datagram uses the compact envelope
(`services/relay/bandwidth-compaction/spec.md`): a 32-bit session the relay
assigns at admission, a 32-bit hop sequence and a 4-byte truncated HMAC, 13 bytes
in all. History packs encode each record relative to the previous one and decode
alone. The receiving client rebuilds the same canonical records, so journal,
replay and federation are unchanged.

In a match played through relays, any player
can use the Pause key or Options' **Pause All Players** / **Resume All Players**
button, or type `/pause` or `/resume` as a whole line in match chat. Such a line
goes out as chat to its recipients like any other, so they read who asked; in a
match without synchronized pause it answers that pausing is not available.
A pause marker follows the relay's last committed frame; clients finish that
same frame and stop. Resume uses a separate authenticated control, so it works
while simulation ticks are stopped. Both markers use the normal ordered
history and replay recovery, and each names the player who asked: once a
client's world reaches one, the other players and watchers read "<name> paused
the game." or "<name> resumed the game." A rejoining game shows only those its
world reaches after catching up. Each game also keeps a message row while its
own request waits for the relay and while the match is paused for all players.
Connections, chat and ticket renewal keep
running; accepted gameplay inputs wait for their assigned frames after resume.
Opening Options alone remains local. After a resume nobody can pause again for
30 seconds. Confirming Leave resumes as needed until the queued EXIT executes.
Shared paused time is excluded from the score-screen duration.
A match spread over several relays pauses the same way: its first relay decides
for all, every relay stops after the same frame, and the match runs on once each
has heard of the resume, a few tenths of a second after it was asked for. While
relays are being updated, a match that still has an older one among several
cannot pause. A direct LAN match cannot pause.

In a match played through relays, any player still in it can set the match's
game speed for everyone from the Esc menu: the Game Speed slider on Game
Controls, the page the menu opens on, runs from Slowest up to the speed the
lobby set. In gamemd the same slider sends the GAMESPEED event for every change
in a network game, with no limit (`0x004E1DE0`; `EventClass::Execute` type 13,
`0x004C794B`). Closing the menu with the slider moved sends the relay a Speed
request (relay README "Speed"); the relay appends a speed marker after its last
committed frame and seals at that speed from there. Every game, and every
watcher, opens the next frame with that player's GAMESPEED event, so each world
stores the new speed, which SpeedNormalize reads for animation and action
delays, at the same frame, and a replay does the same. Every other player then
reads gamemd's own line, "Player <name> has changed the game speed setting.", in
that player's colour; the player who moved it reads none, as in gamemd. The relay
refuses a change sooner than 10 seconds after that player's last, or while the
match is paused, and their game says why in a line. The slowdown below still
works under it: it slows the match below the speed set and raises it back to
that speed, never faster. The slider shows only once the relay says every
player's game takes speed changes. In a match spread over several relays the
first one decides for all, and the slider stays hidden while an older relay is
among them; a direct LAN match keeps native
GAMESPEED, whose line now names a sender too. These matches have no
Connection and Speed pair on the Game Options page (FF's): the relay reads
neither. All players and watchers run one build ([build check](#build-check)),
so only the relay's version can differ: a relay without Speed answers nothing,
and the slider stays hidden in matches it runs; rolling the relay back does the
same for the matches it starts.

Pushed clients use a local adaptive playout schedule based on socket receipt
timestamps. It starts with no added buffer and can reserve at most 20 ms or one
frame, whichever is smaller, to absorb jitter. An early receipt moves the
schedule earlier, so no hold exceeds that reserve. Stable delivery gradually
reduces the reserve. The relay still owns the clock; local pacing never changes
commands, simulation order or another player's progress. A stalled or slow client
catches up through at most eight ordinary simulation transactions or eight
milliseconds per service wake, then yields to input. It draws once no frame is
due, so a client that draws slower than the match rate shows a steady number of
frames per picture instead of falling behind and catching up in bursts. A
picture stands at most four recent draw times (at least 50 ms): the simulation
may take the four fifths of the time the relay expects a player's tick cost to
hold. It never skips simulation ticks, and pacing never interrupts an
already-started frame transaction.
An agreed resume resets the local playout clock so paused time creates no catch-up debt.

A player whose PC cannot keep up slows the match, within limits. Each client
reports about once a second whether it is catching up (frames have waited on it
for two seconds) or behind (also, two seconds in a row, it ran some but fewer
than the relay sealed). A hidden window, a paused or rejoining match and a world
that ran no frames never count as behind. The relay then seals at the fastest
Game Speed rate at most nine tenths of what that player ran, so it also drains
the frames waiting on it: at least one row slower but never more than two rows
below the game speed players set, the match's own until one does (60 frames a
second goes no lower than 30), with at least five seconds between changes. A client also reports its 90th-percentile tick
cost: a player whose ticks would hold the rate only draws slowly and slows nobody,
unless it stays behind for two seconds running fewer frames than the relay seals,
when what it ran decides. Nor does the match speed up past nine tenths of what such a
player ran while behind, for five minutes, unless its ticks got a tenth quicker since.
After 30 seconds with nobody behind or
catching up, not counting paused time, it tries one row faster; a slowdown
within 30 seconds of that doubles the wait, up to five minutes. Every client
shows "<player> is slowing the game down." and, once the match is back at the
speed players set, "Game speed is back to normal." A rate change is a marker in the
stream, so only playout pacing changes: the simulation, its saves and replays
keep the match's own frame rate, and a replay plays at that speed. A match
spread over several relays slows the same way; its first relay decides for all.
Native lockstep instead slows every match to its slowest player (ProcessNetwork
`0x00647BF4..0x00647E6D`).

Continuous pacing (certificate flag bit 2) lets the relay seal at any whole
rate between 10 Hz and the speed players chose. A player must have complete
frames waiting locally before the relay reduces the rate. An expensive tick,
a gap in delivery or a burst of frames the client is already draining is
insufficient on its own. Two recent reports can establish an overloaded
simulation or a large shortfall. If ticks fit the budget and the client is
less than a quarter behind, the relay allows another reporting window for
the client to catch up.

The clock can drop by up to 25% or rise by up to 20% every two seconds.
It leaves room to drain queued frames. If a client demonstrates higher
throughput while catching up, the relay can use that immediately. Otherwise
the relay first tries a small increase after 12 seconds of keeping up.
Repeated failures extend the wait to 90 seconds and then five minutes for
that player. The same rate markers pace every participant. Players' chosen
speed, simulation rules, saves and replays are unchanged.

Slowing has limits, so the relay also tells everyone who still cannot keep up. A
player whose game has lagged for 10 seconds (each report catching up or behind)
and then reports it is behind is named in every player's status until their
game has reported keeping up for 5 seconds (relay README "Behind"). The others
read "<name> can't keep up with the match." and later "<name> has caught up.";
that player reads "Your computer can't keep up with the match." and "Your
computer has caught up." A player who only catches up, as after a hitch, is not
named, and one who goes silent or leaves meanwhile has not caught up. A
minimized, covered or rejoining game reports keeping up, so after 5 seconds of
it the others read that its player caught up; a game rejoining or leaving shows
its own player neither line. Watchers read neither. Pace
reports from released games (0.4.0 and later) count, so a slow player on a
released game is named to the others; a released game ignores the names, and an
older relay names nobody. In a match spread over several relays, each relay
names its own players and tells the others; players homed on an older relay are
never named. Rolling the relay back stops the lines; it changes no match.

The lobby enables continuous pacing only after every participating relay and
every admitted game build support bit 2. An older game rejects the grant with
“invalid gameplay clock”. An older relay silently drops the Ready request, so
an upgraded game can keep retrying. For a rollback, stop issuing continuous
certificates to new matches and let active continuous matches finish before
downgrading their relays.

When the lobby admits a match on three or more relays with federation
adjudication, a relay missing for ten minutes ends that match without a winner.
A short outage keeps its place. Losing a player's own connection still follows
the ordinary reconnect rule below. Each surviving relay propagates a confirmed
failure even when the missing relay coordinated the start; it creates no player
departure or simulation frames to bridge the gap. Current games and watchers
show what happened, and released games show a connection failure.
The relay and lobby compatibility gates are in [the relay guide](../../services/relay/README.md).

The relay keeps a bounded RAM cache and the full match journal on disk. The
journal is not encrypted: it holds plain commands and relies on file permissions. Temporary connection loss keeps the player's identity, units, input cursor
and world in the match; the client renews its ticket and reads missed frames when
connectivity returns. The game shows Reconnecting or Catching up as a message
row while healthy clients continue. Such a row, and the shared pause's, stays
in the message list while its state lasts; it comes and goes only once the
state has held for a second, so a short dip adds no row. Once the relay has
heard nothing from a player of a started match for 10 seconds, the other
players read "<name> is not responding.", and "<name> is back." when it hears
them again; watchers read neither. The other players read the same of a player
their match began without, until that player's game has loaded. The relay
names silent players in each player's status (relay README "Silence"). A
released game ignores the names. An older relay names nobody, so a game on it
shows no such line; in a match spread over several relays, players homed on an
older relay are never named.
A game's network thread keeps the relay hearing from it through a long frame or
loading step (its keepalive, and the UPLINK heartbeat of spec §6.6), but not
for a game that is gone: it stops once the game crashes, from the moment the
crash box shows, or once the game thread has not serviced the connection for
60 seconds. The others then read "<name> is not responding." 10 seconds later
and the ten-minute limit below starts, as for a closed game. A frozen game that
recovers is heard again; no Leave goes out, so the launcher can still resume
the match. A crash also silences a LAN match's sockets. A healthy game
whose window is minimised or covered after relay admission continues its
connection checks, loads its map and enters the match without a redraw.
The game thread services that work and the crash/stall limits stay in effect.
An older game can still fall silent in that window, and the others can start
without it.
The relay and the packets are unchanged. A released game keeps sending for a
crashed or frozen game, so it is never named.
The keepalive is a PING every two seconds, which the relay answers with READY.
An established connection that traded other packets both ways within those two
seconds skips it: in a match the game's UPLINKs and the relay's pushes already
keep each end hearing the other, and the relay treats every packet of a
connection as it does a PING. The keepalive's own packets do not count, so a
connection with nothing else to say pings every two seconds, and one that
falls quiet within four. The relay and the packets are unchanged; a released
game pings through its matches as well, and both kinds play in one room.
After ten minutes of silence the relay removes the player
through the same stream. A game that has had no answer from the relay for that
long, and 15 seconds more, releases its relay route and sends it nothing more:
its place is gone, and a game whose ticket lapsed gets no answer that says so.
A match the relay orders then ends with the game-server connection message, also
one person's who watches AI play; any other one-human match plays on without the
relay. Like a native lost connection, a removal for silence
destroys the player's House and shows "connection lost"; a player who quits still
leaves through EXIT. While Reconnecting, the relay cannot sequence that EXIT, so
a confirmed Abort Mission returns to the shell once the relay has been silent for
three seconds; the client's relay Leave, or else that silence, removes the player. A
relay that answers counts as unreachable too once the running match's stream has
stood still for five seconds, or a resume has gone unanswered that long, as
when another relay of the match is out of reach. Silence that long, explicit Leave, joining another online
match on the same relay, or the match's final frame after 24 hours of play ends
membership. The relay
remains required for progress.

A closed desktop game first sends the lobby its `finish` and the relay its Leave, also
while it still loads, waiting up to three seconds for them. On macOS, Quit in the menu bar
or the Dock counts as a close only while an online match loads or waits to begin. A process
that left a match without Leave (a crash, a closed browser tab, or a closed game whose Leave
did not arrive in time) can be replaced within that silence limit. In a match of three or
more on one relay that includes a process that ended while it loaded, whether or not the
others have begun.
The launcher receives a fresh `[Relay]` section with `ResumePings`, the timing vector
every client started with, and `ResumeCursor`, the end of the lobby events that process
already consumed. The new process skips the start barriers, loads the same world
without reporting progress to the others, and reads the whole stream from sequence 1 as
ordinary catch-up. It learns its batch counter from that stream, so it submits nothing
until the world has caught up; local orders given until then are dropped, and effects
and voices stay silent. It asks to pause or resume only once the relay's pause status has named the
last request the process it replaces sent, and numbers its own past it. The relay
refuses a different world, build or rules as an agreement mismatch.
Abort Mission during this replay leaves as it does while Reconnecting.

For a match started in the desktop launcher, this also works after a launcher
or computer restart. Open the launcher on the same computer under the same
OS user and choose **Reconnect to Match** before signing in again. Until
the player chooses it, the launcher only checks for a local unfinished game.
Reopening the launcher never renews the relay's ten-minute deadline.
Signing out or signing into a new session cancels recovery on this computer.

The launcher keeps one private recovery file in its local application data.
It contains the current lobby session, roster, seed, map location, mod and
room settings. The player process adds the agreed timing before it loads the match,
holds a separate lock from then on and updates the record's timestamp while
connected during play. After a crash while loading, a reopened launcher counts its
ten minutes from that timing. Recovery requires
the same lobby and a fresh grant for the original match and seat. The
launcher discards the file on expiry when it next checks, on dismissal or
when the lobby refuses the session or match. A normal quit or a final
result clears it even if the launcher is closed. A spectator watching a
match from the lobby has no player seat to recover.

### Diagnostic replays

A battle on an authored map, offline or over the network, leaves one `.vrep`
file in `replays/` when it ends, when the player quits it or closes the game, and
when another match or save is loaded in its place. The file holds the whole
match and its map; there is no other file beside it. The folder keeps the newest
20 that the game named (`replay_tick…`). Rename a file to keep it, or change the
number with `[VERA] ReplayKeepSegments=` in `VERA.INI`; `CompressReplays=no`
keeps every file. The game's Replays page lists the newest 20 of them; the launcher
lists them all.
An offline skirmish loaded from a save does the same, and its replay begins
where the save was loaded. A replay that begins at a save opens only in a
version of the game with the same save layout. A save from before this has no
replay, nor has a loaded match with mod or map modules.
What cannot be played back leaves a JSON log of its commands and hashes for a bug
report: campaign missions, generated maps, a network match from the point where
the player rejoined it, and a match that an internal error cut off. So does a
match whose `.vrep` could not be written. The folder keeps as many of those, counted
apart.
`vera20k --replay <replay> --ra2-dir <retail-directory>` opens read-only
playback with camera controls and Escape to close.
`vera20k --replay-verify <replay> --ra2-dir <retail-directory>` reconstructs the
accepted launch and replays the production frame transaction without connecting
to the lobby. Startup version, rules, map bytes, seed and initial state must
match. Playback checks the recorded state hashes.
On desktop, `VERA20K_REPLAY_ACTOR=<stable object ID>` logs the drawn and committed
screen positions of a visible unit body at each frame hand-off, including the
selected sprite frame for SHP infantry and SHP vehicles. For aircraft
these positions include the body offset from the flight locomotor. Playback uses
its ordinary cadence, including pictures between logic ticks. Keep a Multiplayer
Campaign map at its recorded logical path under `campaigns/<series>/`. When names
collide, the loader chooses an installed copy by the recorded digest. For
recordings with a bare map filename, the launcher can use an exact SHA-256
match from the replay directory or its parent. Generated maps and solo campaigns
lack standalone diagnostic startup.
`--replay-verify` uses the recorded room rules when present. Older recordings
use the installation’s rules and still check the recorded simulation hash.

An offline skirmish records what its bots and computer players do next to the
player's commands, so its replay runs neither: a bot may change, or be gone.
It also keeps one restorable world a minute, so playback can jump.
Team missions the original AI sends out are still simulated, not recorded, and
so are the rules; a change there shows as a state hash mismatch. LAN and online
matches, and recordings from before this, name their bots and run every
computer player again.

`vera20k --replay-convert <recording> <new.vrep> --ra2-dir <retail-directory>`
turns such a recording into one file that no longer needs them. It plays the
recording with its original bots, plays the result again without them, and
checks every recorded state hash and the final score both times. If this version
of the game does not reproduce the recording, it names the first tick that
differs and writes nothing. It never changes the recording and never replaces an
existing file. The new file can jump like that of an offline skirmish.
Convert while the bots are still installed. The command looks for them in the
`Bots` folder of your settings, or of the folder that `--settings-dir` names.
Solo campaigns, matches with mod or map modules and recordings in an older
replay format cannot be converted. `--replay` and `--replay-verify` open `.vrep`
and JSON files, and the replay list shows those in `replays/`.

`vera20k --replay-verify <recording.yrrp> --ra2-dir <retail-directory>
[--client-dir <cncnet-directory>]` plays a recording made by the CnCNet client
9.5.3 or 9.5.4 by that client's rules, without a window. It needs the client's
own `cncnet.mix` and `ares.mix`, and `ra2mode.mix` for a match with its Red Alert
2 rules, from the game folder or your CnCNet folder. VERA does not include them.
A missing file, or one that differs from the recorded match's, is named and
nothing is played. So far only Battle matches between two people without
spectators play. A recorded map with VERA's Wasm modules is refused, because the
client did not run them. Files that the map includes (`[#include]`, `$Include=`)
are not read.

VERA cannot reproduce a whole recorded match yet. In the full matches tried, the
game leaves the recorded one early, and most later orders no longer fit. A
recording holds the low half of the original's sync checksum for each frame. The
command computes the same one and prints the first frame where the two differ
(`first_difference`). No difference shows in the checksum before that frame. The
checksum covers where objects are and face, the order they are kept in and the
random numbers, but not money, health, production or missions, so a difference
in those shows only once it moves something. The command plays all frames anyway
and prints how many orders named an object this match does not have
(`unknown_objects`) or one of another player (`foreign_objects`). A few of these
are normal, because a unit can die or change hands between the click and the
order. The command exits with 0 only if every frame has a recorded checksum and
all of them agree. If a player's first orders, within the first 400 frames, already miss their
objects, the start was most likely wrong, and the command stops with an error.
`complete` is false for a recording that was cut off, which plays up to its last
whole frame. A match with the client's Red Alert 2 rules plays as the client
runs it, in the Yuri's Revenge program, and not by the rules of VERA's RA2 Mode.

`vera20k --replay <recording.yrrp> --ra2-dir <retail-directory>
[--client-dir <cncnet-directory>]` shows the same match in the game window, with
the same result as the command above. Without `--client-dir` it looks for the
client's files in the game folder, in the recording's folder and in the folder
above that. `--replay-verify` looks there as well. The replay bar pauses, changes
speed and jumps. Once a frame's checksum differs from the recorded one, the status
line names the time from which the match is no longer the recorded one, and the
match plays on. Your own mod, RA2 Mode and Ares, Phobos, Kratos and NPatch
settings do not apply to it. `--replay-capture` and `--replay-video` do not take
these recordings.

On Windows, macOS and Linux the replay list shows these recordings too, from
`replays/` and from the `Replays` folder in the game folder, by date with the
`.vrep` files. If the client is installed in the game folder, its files are
already there. Otherwise put them beside the recordings. The two client
versions have different `cncnet.mix` files: with the recordings in `Replays`, put
one beside them and the other in the game folder, and the right one is taken.
**Watch Replay** first checks the recording and these files and says what is
wrong. The game then starts again to show the match, because it plays with the
client's files. Esc brings back the game as it was, with your mod and settings,
on the replay list. If the launcher had signed you in, sign in again before you
play online. Closing the window quits. The two players are called Player 1
and Player 2. At the end the status line also says if the recording was cut off,
or if some frames had no checksum to compare. VERA never deletes these
recordings. With a protected mod that the launcher unlocks, the macOS app asks
you to start without the mod first.

Diagnostic JSON checks the log and startup versions before decoding the body.
Save a new recording after upgrading from an incompatible version. The
standalone native replay format has its own compatibility rules. [Campaign
replay commands](campaign-manifest.md#replay-a-played-stage)

Fresh LAN and online games also seed the bridge-repair MapGen RNG from the
agreed match seed, instead of retaining each player's earlier random-map or
bridge-repair history; on a generated map this replaces the cursor the map's
generation left. The cursor is part of the world hash the start agreement compares,
so a difference stops the start; the per-frame sync checksum does not include it.
Rejoining and watching rebuild this same start before replaying the relay's
history. Offline games carry the cursor over from the previous game as the original
game does, but right after a network match that is the match's reseeded cursor,
not the one the original game would have kept. This adds no
packet fields; older builds are refused by the existing build check, and a
rollback restores that build's earlier retention and checksums.

| Responsibility | Authoritative owner |
|---|---|
| Pending and scheduled simulation commands, native event dispatch | `sim::command_queue`, `sim::world::network_commands` |
| Event compression/decompression and persistent caches | `net::event_packet` |
| Packet construction, cumulative counts and peer frame progress | `net::command_exchange` |
| Shared reliable send queue, retransmission and response-time history | `net::reliable` |
| Global application message admission, acknowledgements and retirement | `net::global` |
| UDP sockets, datagram checksum, retained raw send attempts and the client relay route (session, renewal, Leave, absence release, ordering inbox) | `net::udp` |
| Startup agreement, native send cadence and command wait; online, the relay timeline's assembly, its departure records and the checks that end the match | `net::live_commands` |
| Certified online clock, immutable command history and bounded push/replay delivery | `vera20k-relay-protocol` |
| Local adaptive playout and bounded catch-up presentation | `app::match_runtime::frame_pacer` |
| LAN packet layouts and setup payload framing | `net::lan_messages` |
| Participant membership, admitted endpoints and launch state | `app::match_runtime::session::MatchSession` |
| Multiplayer frame-checksum history (`B04474`) and its comparison gate | `sim::command_queue::FrameChecksumState`, held by `app::match_runtime::sim_host::SimHost` |
| Discovery projection, physical LAN lobby/setup service and the host's options | `app::lan_service` |
| Online session, lobby and relay-admission adapter | `app::shell_wol::live_service` |
| Shared map source, generated staging and verified transfer admission | `map::source`, `app::shell_network_setup::maps` |
| Setup UI, map admission and pending handoff | `app::shell_network_setup` |
| Production frame boundary and post-Logic continuation | `app::match_runtime::sim_tick` and `sim::world` |
| Connection dialogs, votes and participant cleanup | `app::match_runtime::network_match` |

Simulation never reads a socket. The app lends the transport-backed command
boundary to the simulation at the established multiplayer queue phase. A pending
network wait saves the post-Logic continuation; resuming it does not repeat Logic
or input admission. Presentation and local input state do not select the shared
simulation update order.

An online room allows five minutes without progress on a map upload or download.
Each accepted chunk renews the timer. A guest whose download fails can choose Retry
in the room to check the current map again and fetch it from the beginning if needed.
Map verification and readiness still gate the start. This uses the same requests as
the first download. Earlier guests can rejoin to try again.

The service retains admitted setup traffic in the global receive queue during
the asynchronous lobby-to-setup transition. Loading retains the frozen setup,
so that transition guard does not block loading progress. Row bindings and
participant membership remain distinct: replacing a human row sends the native
kick, while its departure removes the admitted participant and endpoint.
In VERA's rooms the host's own kick also keeps that address and name out for five
minutes: their joins get the VERA-only denial reason 9, shown as the join ban.

A LAN host sends its full options and its roster as VS31 setup payloads, split over
the reliable global channel (`net::lan_messages::extended_setup`), in place of gamemd's
options text (`0x005DBB60`) and roster packet. The options are a JSON envelope with
`agreement`, `current_speed`, `game_speed`, `admissions`, and `body`. The body
uses `kind: "stock"` and carries `random_map` and `room`. The stock room holds the
seed, setup options, mode, map and metadata, each player's side, colour, start and team
by name, and every row's AI words. A guest applies the envelope to its admitted
participants and reapplies it for a late Type3 only in the same admission epoch and
revision (`app::lan_service::options`).

The build agreement identifies the envelope revision through the existing
source-derived build identity. Mixed builds are refused at join with reason 8, so a
guest reads options only from its own build. An invalid room update, one that names
another build included, uses `VERA:LanOptionsInvalid` and ends that setup. After a
rollback, two games running the earlier build exchange its earlier layout. The
lobby, relay, and VS31 fragment framing keep their existing formats.

When a room member visits the public lobby and joins another game, the client
asks the lobby to admit them directly. A wrong password, a full room or a
closed destination leaves their original seat, host and settings intact.
A successful join moves them once. A lost reply retries the same command ID.
Earlier clients leave first; a lobby without visits never offers this switch.
The game, lobby and relay exchange the same messages.

Simulation WASM modules run locally on every peer. The existing mod-file
digest covers a selected mod's loose rules module, and an embedded module
travels with the agreed map. Module state participates in the match checksum.
The source-derived build identity refuses a mixed room before simulation.
Peers on the same earlier build use its earlier behavior after a rollback.

A client module (`ui.wasm`) can send up to 96 bytes to its simulation module
through the ordinary player command stream. LAN, the relay and replays carry
the same record. The simulation checks the sender and message limits on each
peer. The host's `automation_allowed` launch setting defaults to off and enters the room's
rules digest when enabled. The build check runs before peers exchange module
messages, including after a rollback.

In VERA Online game rooms, the lobby sends rank badges as part of the join. The
newcomer sees the room's badges, and everyone already there sees the newcomer's badge
as their name appears. Released clients use the same ladder messages. After a lobby
rollback the badge arrives with the client's usual lookup. [Lobby protocol](lobby-protocol.md#ranked-games)

A VERA room's Teams count, which only its host sets, travels with the host's options:
online as `launch.options.teams` ([lobby protocol](lobby-protocol.md)), on LAN as
`body.room.options.teams`. With it set, the host keeps every seated player on one of the
room's teams, so guests only show what the host sends. A LAN guest from before Teams is
refused at the build check. Online, an older guest cannot
read the host's options while Teams is set and says the update was invalid, in a room
that cannot start, since its players' versions differ. A lobby from before Teams
refuses the field; the host's game then turns Teams Off, says so and sends its options
again without it. A lobby that lists matches to watch already supports Teams, the queue
and the room rules. A refusal from it leaves the settings in place. The host checks the
map has enough starts for the playing teams, people and AI before publishing, so they
can change the map or the seats while keeping their room settings. A room has 2 to 15
teams, named A to O. A count outside that range, from a room or a peer, leaves Teams
Off.

A room's list and its seats come from one number: the rows that admit players. That
is the map's capacity, and the host's observer row adds one more row when the room
has one: a WOL room holds the six rows of the original service (`0x005E6440`), or two
in a tournament room, and the host's observer row adds a row only when the capacity
is under that limit (`0x005EC4A3..0x005EC4EF`). The list shows exactly those rows, so
a newcomer takes a row the list shows and the room refuses the next one, instead of
seating a player in a row nobody sees. Nothing new travels: a player's row travels
as before, and a room of mixed versions seats as many players as the host's rows
allow. An older host keeps its own rows, and a rollback does again.

In a VERA room whose mode has teams and Teams set, people play only on a team. A newcomer
comes in watching while a spectator seat is open and takes a seat with a team header's
Join; a guest who picks no team watches instead, and with no spectator seat open the
host seats a newcomer on the team with the fewest players. With Teams Off the room is
one box without a caption, free-for-all, and seats newcomers as gamemd does: turning
Teams Off takes every player and AI off their team, the Team lists close and the host
keeps a guest's team pick off a team. People who still play keep a start they share, and
an AI on a start someone else holds goes back to Random. Nothing new travels: guests send their picks as before, and a released guest, whose
team headers have Join too, takes a seat the same way. An older host still seats a
newcomer on no team; a newer guest lists that player under a No team header without
Join. A rollback seats newcomers as before.

With Teams set the map does not limit who plays, only the room's Max players does, so no
team is ever full: a team's people share its bases where the map runs out of starts
(`MatchSession::network_shares_bases`). People and AI past the map's seats sit in the
room's spare rows. The host's LAN options carry all thirty AI rows on any map, where
gamemd's text carries eight for a map of up to eight players; a guest of another build is
refused at the build check. At Start Game, Team Starts gives
each team a start and the spare starts to the teams with the most players for each; a
team's people on one start share its House, as players who pick the same start do, and
each AI there starts in its own House beside them, its units on the cells nearby
(`SkirmishLaunchSession::shares_bases`). The map then needs a start for each team.
Start Game keeps the start each person picked, whatever their team: the people on one
start play for its leader's team, and Team Starts seats the rest around them. Where the
picks would leave a team no start, a team that picked several gives up the one the fewest
people picked, until every team has one: the players there move together to another of
their team's starts, so people who share a start still share one. An AI keeps a start it
shares only with its own team. Turning Teams Off keeps people who share a
numbered start together. A map change keeps that group if the new map has
the same numbered start. Each shared army leaves room for another opponent.
Any players who no longer fit watch, and AI without a start leave.
Anyone who comes to watch holds no start. Nothing new travels: the
host's options carry each player's row and start as before, and a room of mixed versions
cannot start. Online the lobby checks the map's starts against the bases the room needs,
and the host's game checks the same count before it publishes and says the map is too
small ([lobby protocol](lobby-protocol.md)). A lobby rolled back past this is from before
Watching as well, and refuses the host's options once more people and AI play than the
map has seats; the host's game then drops the Superweapon Limit, the host rules and the
queue, then Teams, one at a time and saying so each time, after which the people past the
seats watch. A rollback of the game seats no more players than the map has starts.

AI play in a VERA room while people watch, unlike in gamemd's room (`0x5EC9F0`'s
TXT_NO_AI_WITH_OBSERVER, and WOL's TXT_NO_AI_OBSERVATION at Start Game): the host keeps
the spectator seat open with AI in the room, and a guest may watch beside them. Nothing new
travels. A lobby from before this refuses to start such a game, and the host's game says
the match could not start. An older host keeps gamemd's rule, and a rollback keeps it
again.

A VERA room's Max players counts everyone in it, players and spectators, at most its
thirty rows less its AI. Its host sets it at Create Game and changes it in the room with
the team bar's Room size, which the host's game advertises again to the lobby; a lower
size sends no one away, it only keeps newcomers out. The host may watch too, with the
Spectators' Watch or by dragging its own row there, and plays again with a team's Join,
as a guest would; someone else, or two or more AI, must play for the match to start.
Nothing new travels. An older host keeps its Create Game Max players and always plays,
and a rollback does again.

Everyone in a VERA room may watch while two or more AI play, a match gamemd's room never
starts. It runs until one AI, or one team of them, is left: no spectator's defeat
decides it, and the AI left do not band together when one falls (`[AI] Paranoid`). Its
spectators look on from one start, which the first AI then takes, so the map needs a
start for each AI. The lobby places its relay by the people watching and lists it to
watch like any match ([Watching](#watching)), also when one person alone watches, to
games that can watch it (`Vera-Watch-AI: 1`). Nothing new travels. A lobby from
before this refuses to start it, and the host's game says the match could not start; an
older game keeps its rule that someone plays, and a rollback does again.

Offline Skirmish starts the same match (VERA's; gamemd's Skirmish page has no observer):
the player's own Side list ends with Observer. An observing player holds no colour, start or
team, and the page shows one more computer row, so the map seats a computer in each of its
starts. Start Game asks for two computer players or more, not all on one team, and the
match runs as a room's does until one AI, or one team of them, is left. The last setup
(`SkirmishSetups.ini`, `Player=-3,...`) remembers that the player watched; the profile keeps
the side and colour they last played. A single-player `spawn.ini` starts it too
([external launches](spawn.md#spectators)).

Bot modules can play the computers ([bot seats](rfcs/0001-wasm-extension-modules.md#6j-bot-seats)):
a Skirmish computer row can pick a `.wasm` file from the Bots folder, and a launcher seats one with
`spawn.ini`'s `[HouseBots]` ([external launches](spawn.md#bot-seats)), offline or in a network
launch. The launch carries each seat's file name and SHA-256. Every game reads the file from its own
Bots folder and refuses the match when the file is missing or differs, saying which seat and file.
The bots' module slots and seat claims are part of the world state each network start compares, so
games that seat different bots do not start together. A released game without bot seats does not
read `[HouseBots]` and seats the game's own AI. Its start state differs from a newer game's, so a
mixed match is refused at the start, and a rollback leaves bot seats unread again. No bytes travel.
A launch file's `[Relay] Room` plays the room's `bot_seats` (the launch JSON names them only when
there are some). v0.4.7 and older read no `[Relay] Room`: they play `spawn.ini`'s own seats with the
game's AI, so the start refuses them as above. A build that reads rooms but has no bot seats refuses
such a room file as invalid, and the launcher reports the failed start. No lobby or relay message changes. VERA's LAN and online room pages do not offer bot
seats yet.

A VERA room whose host leaves stays open when every game left in it said at sign-in that
it can take over (`Vera-Host-Handover: 1`, sent by every game built with this): the
lobby makes the player who has been in it longest its host and sends `host_changed`
before the old host's `member_left` (docs/en/lobby-protocol.md "Host handover"). The new
host's game opens the room again from its own room settings, as Create Game does, and
seats everyone still there, raising its Room size and opening the Spectators where its
own settings would leave someone out; the others' games enter it again as after a join.
A room named as games name rooms (`<name>'s_game`) takes the new host's name unless
another open room has it; the room is listed to the new host's version and stays ranked
or unranked as it was created. The chat stays, and it says who left and who hosts now. A
room that comes back after its match without its host goes to its next player the same
way, through `room_reopened`. In a room with an older game in it, or a Quick Match
room, the guests receive `channel_left` when the host leaves. Released games already
close the room on that event. Rolling the lobby back can also show the old generic
refusal before the close. A lobby from before host handover closes every such room.

A host's Auto-ready (docs/en/lobby-protocol.md "Auto-ready") rides in its options as
`auto_ready`, sent only while it is off and only to a lobby that lists
`auto_ready_option`; LAN rooms carry it the same way. Missing is on: a released game ignores
the field and accepts by itself, and the lobby's start still needs every player's `ready`,
so a mixed room starts the same way.

In a VERA room before its start, the host and every guest can press Lobby to look round
the public lobby while staying in the room, and Back to Room shows the room again
(docs/en/lobby-protocol.md "Visiting the lobby"). The room goes on hidden: its chat, picks,
readiness and newcomers keep reaching the visitor's game, and the host's game keeps
seating newcomers. The room's start brings everyone back to it. The new commands are
`visit_lobby` and `end_visit`, and the lobby marks the visited lobby's `joined`, `chat`,
`member_joined` and `member_left` with `visit`. Released games never send the commands,
and nobody else sees a difference: a visitor is a member of both channels, listed in the
public lobby too. A lobby from before this lists no `visit_lobby` among the sign-in
answer's `features`, so the game greys Lobby out. One rolled back after the sign-in
refuses `visit_lobby`; the game then says it could not go to the lobby, and the player
stays in the room. A rollback during a visit leaves the visitor in both channels: the
older lobby sends the public lobby's events to their game unmarked, which takes them as
the room's, and refuses Back to Room's `end_visit` and their lobby chat with a notice. A
host who visited then seats the public lobby's newcomers in their room; the older lobby
refuses options naming them, so the room cannot start until those players leave the
public lobby or the host leaves the room, and a visitor who joins the public lobby again
is listed twice. Roll the lobby back past this only when no room has a visitor. The
public lobby lists a stranded visitor until this lobby is back and they leave the room
or sign out; an entry whose session ended under the older lobby stays listed until
the store is fixed.

Games 0.3.2 to 0.3.4 had a host setting, Balance automatically, that travels online as
`launch.options.auto_balance` and had the lobby balance the room 5 seconds after who
plays or the Teams count changed. Current games neither offer it nor send it. A current
guest reads and ignores it in such a host's room, which cannot start anyway, since the
versions differ: the guest's Team list and team headers' Join stay open, that host's
game keeps the player's team, and the guest is told the host did not acknowledge the
choice. That host's own balance still moves the players. A released guest in a current
host's room sees the setting off; the host's Balance teams, in Quick Team Setup, still evens the teams.

A VERA room queues its spectators for seats. A spectator who asks to play while no seat
is free, with a team header's Join Queue or, in a room without teams, as a newcomer who
prefers to play, joins the end of the host's join queue; Leave Queue, or picking to watch again, leaves it. The host's
game owns the queue as it owns seating: when a seat frees (a player leaves or starts
watching, or the host adds a slot or removes an AI), it seats the first spectator in the
queue as its own Seat would and publishes its options. The queue's order travels online
as `launch.options.queue` and on LAN as `body.room.options.queue`. Every game in
the room lists the waiting spectators first, each with its place before its name, and a
waiting player's own game says its place and when a seat came free. As with Teams, an
older guest is refused at LAN's build check and online cannot read the options while
anyone waits. A lobby from before the queue refuses the field; the host's game stops
queueing in that room, says so and sends its options again, and its spectators keep
watching. A rollback past Teams then turns Teams Off too.

Network rooms seat up to 30 players on an authored map, including maps that seat up to
120 in offline Skirmish. For maps with more than 30 starts, the host advertises 30 and
guests verify the same capacity. Create Random Map and imported random-map seeds support up to 30
starts in a room. The room offers the sizes past Very Large, the added landform and
theaters, Advanced, Fair Starts, Extras, Presets and Export Map. A map for more than eight players stages one `W` slot for each start
(`ScenarioStartStaging::to_w_text`), so its record runs past the native 37 numbers and
512 bytes, up to 2048 (`maps::checked_staging`); it travels as any random map's does, on
LAN in the host's options and online as `random_map` ([lobby protocol](lobby-protocol.md)).
The generated rules digest covers VERA's town catalogue and `[Extras]`, which each game
resolves from its own files, so players whose games would build different towns are
refused at Start as on any rules difference. In a game read the Ares way (Ares.dll
loaded: the mod ships `ares.mix`, or the Ares setting is On) the seed's effective digest
also covers its `UrbanAreas=` key and the generated rules digest Ares' `[Urban]` lists;
the rules agreement already covers which way each game
reads, so nothing new is exchanged. A guest reading the other way accepts the host's
seed bytes and is refused by that agreement, whose text names the Ares setting. A
preview larger than the 512 KiB preview
transfer, as Enormous and Colossal maps make, is written at half size until it fits.
A LAN guest of another build is refused at the build check. Online, an older guest
cannot read options carrying such a map and says the update was invalid, in a room that
cannot start, since its players' versions differ. A lobby from before these maps refuses
options carrying one with 400 `invalid_options`; the host's game says so and keeps its
other options until the host picks a smaller map. A rollback of the game
returns rooms to the eight-player dialog; one of the lobby refuses these maps again.

The host of a VERA room can also set a seated guest's side, colour, start and team from
the guest's row. The host's game checks the change as it checks the guest's own pick and
sends it in its options, as `/balance`'s moves travel, so nothing new goes over the wire:
a released guest shows it as it shows any row the host sends, and an older host just
doesn't offer it. A guest's own pick sent at the same moment carries its whole row and
wins on the host. Online, a game sends its room commands to the lobby one at a time; a
newer options, map-status or ready command replaces an older one of the same kind that
is still waiting, and goes out after whatever was queued before it.
A guest's own pick travels as the `R` words the shell wrote, and the host reads them
with the same owner the room's publication uses (`app::lan_service::picks`): a side
(-3 while the seat watches, -2 for Random, else the country index up to 65535), a
colour (-2 for Random, else the index up to 255), a start (-2 or -1 for Auto, else a
waypoint below the shell's own 120 rows) and a team (-2 or -1 for no team, else the
team index up to 255). A value outside its domain is refused rather than trimmed, so
the row the host stores is the row the room re-applies. A guest of another build never
reaches this path: it is refused at the build check. Online, a pick travels as the
lobby's typed room data, not as these words, so the online wire is unchanged.

### Build check

VERA Online compares the package version and `VERA20K_NETWORK_BUILD` joined by
`:`. Matching version labels alone do not guarantee a match. The build script
hashes the relative paths and contents under `src/` and
`services/relay-protocol/src`, the manifests, `Cargo.lock`, `build.rs` and the
release terrain identities. It treats CRLF and LF line endings alike.

A standard desktop release (`--no-default-features`) and an online browser
package built from the same source can play together. `network_build::add_features`
counts every enabled feature except the test groups, the browser thread pool
(`wasm-threads`), [Android fallback fonts](android.md#hd-map-previews) and,
for an online browser build, `wasm`, `wasm-net` and `wasm-lan`. These last three
select the web host and transports. WebRTC handles browser LAN traffic only.
Both online browser packages use the same gateway and relay protocol.

The offline browser package stays distinct. Development builds with
`dev-overlays`, builds with different gameplay features and older builds
with a different hash remain incompatible. Map, rules and startup agreement
checks still apply.

- LAN: the host denies a join from another build (reason 8), and the guest sees Request
  denied and "VERA20k build or enabled gameplay features differ." (`VERA:LanBuildDiffers`).
  The guest checks the host's build in the join's answer as well, so no room holds two
  builds.
- Online: the sign-in names the version (`Vera-Build`), and every `ready` and `map_status`
  carries it. The lobby hides rooms and matches of another build, or of another version
  where a game names no build, and starts a match only when every player's is equal
  ([lobby protocol](lobby-protocol.md#sign-in-headers)); a watcher's game compares its own
  with the match's before it loads. A game of the newest release's version on another
  build is told it is not the release ([current production path](#current-production-path)).
- Start: every network start folds it into the start identity the relay and LAN's startup
  compare (`StartupAgreement`), so a launcher's match of two builds, which no lobby
  compares, is refused at its start. That identity also names the world, the rules and
  what the simulation reads from picture and model files ([above](#current-production-path)).
- External launches: `[Settings] ExpectedVersion` is compared with it, as `--probe`
  reports it ([external launches](spawn.md#probe)).

### Room rules

The LAN envelope carries two independent speed values. `current_speed` applies to
the guest's live OptionsClass (`0x005E4DE1`). `game_speed` supplies the setup trackbar
(`0x005E4E01`) and the speed copied into the match at launch (`0x005E74AA`). The
stock body omits the speed, so neither value acquires a second wire owner.

A network room plays its host's rules (`skirmish_launch::HostRules`): the host's
Terrain Deformation box, [Superweapon Limit](superweapon-limit.md),
[Building Production Queue](phobos-building-queue.md),
[Fix Original Gameplay Bugs](original-bug-fixes.md), Unit Rebalance,
[Dropships](dropship-loadout.md), Allow Automation, and `[VERA] WasmBudget=` (read from
`VERA.INI`). The room switches
open as the host's skirmish Game Options and Options page have them (except Dropships and
Allow Automation, which open off so a host opts in per room), and the
host can change them in the room's Game Options. The **VERA20K Pathfinding** checkbox applies to the whole room.
Each room starts on VERA20K, independent of the last skirmish.
These choices travel with the host's options, online as
`launch.options.host_rules` ([lobby protocol](lobby-protocol.md)) and on LAN as
`body.room.options.host_rules`. Every player's game, the host's too, plays
them in place of its own from the next scenario (`ProcessAssets::use_personal_rules`).
The switches compose over the root each scenario reads, never over the
cold start or the shell's Country reads, so every player's one rules registry is the
same whichever rules a room plays. Offline games play the player's own, a network
replay the room's it recorded. A Quick Match room has none: the guest's game drops
any its host sends, and the lobby refuses them there. A
[campaign room](#multiplayer-campaign-rooms) plays none either, whatever its host's
are (`MatchSession::network_personal_rules`). A launcher's network game
(`tools/spawn`) plays them too when its `[Relay] Room` names the online room it plays, with that
room's official ruleset ([external launches](spawn.md#online-rooms)). Without one it has no host
to share them, so each player plays their own, which its
`ExpectedRulesDigest` compares, and the start barrier compares again; it plays
without the Building Production Queue and Dropships, which its probe leaves out too, so a player's
Options page cannot keep a launch from starting. Each computer uses the
[AI selected in its slot](vera-ai.md). The probe also reports the digest in
[parts](spawn.md#rules-parts), which only explain a difference; a launch the digest
refuses names this game's parts in its result. The parts include the effective VERA.INI
settings, including `WasmBudget`, so a launcher can identify and sync differences. Older
launchers can ignore this field. The room's
door, the native rules hash (LAN's join check, online the room's `ex_info`), leaves
the switches out, while the rules
digest compares the ones each game plays.
For LAN rooms with shared INIs and online rooms with an official ruleset, the build check runs at the door and the effective rules check runs after synchronization. In rooms that retain the original INI admission check, the two checks read different files. The door
(`rules::native_ini_hash`, `0x00679D90`/`0x00679ED0`/`0x00679EC0`, compared on LAN at
`0x005E1711..0x005E174D` and online at `0x0079BB16..0x0079BBAE`) hashes the rules root,
every mode's INI, CoopCampMD, AIMD and ARTMD whatever mode the room plays, but no
LANGRULE, theater INI, theater tile or other file of a mod. VERA: the original game's
door hashes the AIMD a retail install ships, which a match that seats no computer reads
(above), and ARTMD without VERA's drawing keys (above), which leaves a retail ARTMD's CRC
GetCRC's. The digest
(`ProcessAssets::multiplayer_rules_digest`) covers only the mode played, and adds
LANGRULE, the theater INIs (a mod's with its changed tiles, else the retail copies), the
switches and a mod's other files.
A legacy admission check can refuse a player for a changed unused mode file.
Official online rooms compare the pinned files after loading. The effective
start comparison also covers the map and its required assets. When the door
still refuses a join because the rules files differ, or the digest a start, each game
says what it changes from the original game, its mod, `VERA.INI`'s INI roots, its
Ares setting where it decides which game opens, changed game files, and a missing patch
1.001 or retail archives that hold other rules, with what to do about those two
(`agreement::original_game_changes`),
or that it plays the original (`agreement::rules_differ_text`);
retail's text for it sends the player to Westwood. Nothing more is exchanged for
that. A player with either of the last two also reads it in red on opening the online
lobby (`agreement::original_files_notice`): a host learns of it from no refused join. A
released game names neither, and its sign-in header no retail archive, so a room with
it names those as before; a rollback does the same. A game of another build is refused at the build check first, so no released
game reads `host_rules`; a lobby from before it refuses the field with 400
`invalid_options`, and the host's game drops the room's rules, says so, and its room
plays without them. A rollback past it plays every room without them. The Superweapon Limit came later, as
`host_rules.superweapon_limit` (2 to 20): an older guest cannot read options that carry
it, in a room that cannot start as its players' versions differ, and an older LAN guest
is refused at the build check. A lobby from before it refuses the field; the host's game
turns the limit off, says so and sends its options again with its other rules. A
rollback past it plays every room without it, as offline games then do.
The Building Production Queue came after that, as
`host_rules.building_production_queue` (`true`, left out while off). An older guest
cannot read options that carry it, in a room that cannot start as its players'
versions differ, and an older LAN guest is refused at the build check. A lobby from
before it lists matches, so the capability check that retires the older rules cannot
tell it apart: the host's game turns the queue off whenever the lobby refuses options
that carry it, says so and sends its options again with its other rules
(`shell_network_setup::lobby_refused_newest_option`). A rollback of the game plays
every room without it; a rollback of the lobby refuses it again, which the host's
game handles the same way.
[Fix Original Gameplay Bugs](original-bug-fixes.md) came next, as
`host_rules.fix_original_bugs` (`true`, left out while off). Its rules data fixes and its
`[General] FixOriginalBugs=yes` land in the scenario root, so the network rules digest
covers it. An older guest cannot read options that carry it, and an older LAN guest is
refused at the build check.

Unit Rebalance came after that, as `host_rules.unit_rebalance` (`true`, left out while off).
It merges optional unit balance tweaks onto unmodified retail unit/weapon sections in the
scenario root (leaving custom mod and map overrides intact), so the network rules digest
covers it. Allow Automation (`host_rules.automation_allowed`, `true`, left out while off)
opens off in every hosted room and enters the rules digest when enabled. Both Unit Rebalance
and Allow Automation make online custom rooms unranked and ineligible for survival scores.
On refusal from an older lobby, the host drops `automation_allowed` first, then
`unit_rebalance`, and then `fix_original_bugs`, so a lobby that supports Retail can keep the
selected pathfinder.

Dropships came after that, as `host_rules.dropship_loadout` (`true`, left out while off). It
gives two dropships where no mod, mode or map sets its own count, through
`[General] DropshipDefaultCount=2` in the scenario root, so the network rules digest covers it. It opens off in every new hosted room; a room that
comes back after a match keeps it for the player who hosted that match
(`MatchSession::keep_network_dropships`). In the game's own rooms, a player who takes over as
host starts with it off. It makes online custom rooms unranked and ineligible for survival scores. An older guest cannot read options
that carry it, and an older LAN guest is refused at the build check. A lobby from before it
refuses the field; the host's game turns Dropships off before any other option, says so and
sends its options again.

Clearing **VERA20K Pathfinding** sends `host_rules.retail_pathfinding=true`. Every peer applies
`[General] AStarCorridor=no` to the scenario root and includes the override in the
rules digest. The room choice takes precedence over map and mode settings. Changing it
clears guest readiness. Replays record the match choice. A lobby that refuses the
option triggers a notice and a retry with VERA20K. Retail games do not count toward
the ladder or survival scores. Quick Match uses VERA20K.

[No Harvester Auto-Attack](no-harvester-auto-attack.md) is a match option beside
Harvester Truce, not one of these rules: the host ticks it on the first page of the
room's Game Options, and every player's match plays it from the launch options, online
as `launch.options.no_harvester_auto_attack` and on LAN as
`body.room.options.no_harvester_auto_attack` (`true`, left out while off). It is not in
the rules digest, which compares what each player's own game sets. Changing it retires
the guests' acceptance, as a change of credits or speed does
(`shell_network_setup::settings_materially_changed`). An older guest cannot read options
that carry it, in a room that cannot start as its players' versions differ, and an
older LAN guest is refused at the build check. A lobby from before it lists matches, so
the host's game turns it off whenever the lobby refuses options that carry it, before
the Building Production Queue, says so and sends its options again
(`lobby_refused_newest_option`). A rollback of the game plays every room without it; a
rollback of the lobby refuses it again, which the host's game handles the same way.

A room's host can give players their own starting credits with the `/hc` chat
command, for a handicap or a bid for a side or a start: `/hc 9050/10950` gives the
players one amount each in seat order, `/hc -950` or `/hc +950` moves that much from
the first of two players to the second or back, from the room's Credits, and `/hc off`
gives everyone the room's Credits again. A player is a House: spectators are passed
over, and players who share a start count once. The line is never sent as chat; the
host's chat log answers it. Amounts range from 0 to 1,000,000. An amount equal to
the room's Credits follows later changes to that setting. Other amounts stay fixed
while the same person (or an AI) occupies the seat. A new player starts with the
room's Credits. Each such player's
roster row shows its credits after its name, and its House starts with them in place of
the room's Credits (`NormalizedSkirmishSlot::starting_credits`); an AI's difficulty
bonus still comes on top, as it does on the room's Credits. A cooperative mission
ignores them. They travel online as `launch.options.seat_credits` and on LAN as
`body.room.options.seat_credits`, a list of `{row, player, credits}` (`row` the
`raw_slot_index`, `player` the person's name, left out for an AI), left out while
empty; replays record them. A change retires the guests' acceptance. A lobby from before them refuses options that carry them; the host's
game drops them first, says so and sends its options again
(`lobby_refused_newest_option`).

The player's [Ares setting](ares.md#the-ares-setting) (`[VERA] Ares=`, or a launch
file's `[Settings] Ares=`) is not a room rule: like the mod, each game reads it at start
and plays its own. The rules digest counts it only where it decides which game opens
(`AresSetting::where_it_decides`, `ProcessAssets::agreed_ares_setting`): On, which makes
every game an Ares game and adds the byte a mounted `ares.mix` adds, unless Auto mounts
`ares.mix` for the game too (a selected mod with one in reach); and Off, which adds its
own words, only when Auto would mount it or the game's own rules (the Rules root, a
mod's LANGRULE) hold an Ares key that Off keeps from turning Ares on. Auto, and a
setting that opens the game Auto opens, adds nothing: a player set to Off plays the
original game with players set to Auto, and one set to On plays a mod that ships
`ares.mix` with them. A player whose setting does decide the game is refused in the
room, and that game's text names the setting (`agreement::own_changes_text`). Off also
keeps a mode's or a map's Ares key from turning Ares on, which no room knows before the
match loads: each game adds whether Ares plays in the match it loaded to the rules its
start certifies (`agreement::start_rules`), so those players are refused at the start,
and the game set to Off names its setting there (`agreement::start_changes_text`). The
other players' games cannot tell why and say only that another game differs. Nothing new
is exchanged. A game from before this is another version and is refused by the build
check first; a rollback compares the setting itself again, and one past the setting
reads none and plays Auto.

The launcher probe and the room compare whether the startup rules enable Kratos.
The named rules part is `settings.kratos: true`. When Kratos is off both the agreement
bytes and the rules parts keep their previous form. The final start also compares
the loaded scenario, which can change the eligible infantry and their art. The client
names Kratos when it is active. Older lobbies can ignore the optional `kratos` sign-in
detail. Older clients and a rolled-back client keep the existing version and rules
checks; a mismatch refuses the start.

NPatch follows the same rule, with its launch setting as well as its data answer.
The rules parts are `settings.npatch` (any NPatch feature or fix plays) and
`settings.npatch_fixes` (the NPExt fix chains play); `settings.ini.VERA.NPatch`
carries the VERA.INI value a launcher copies. The startup agreement bytes carry
the same two effective answers. A game with no NPatch and Auto adds none and
keeps the previous form. On and Off are compared through what the startup rules
play; a map or mode that changes the answer is compared at the loaded match's
start. A mixed room with a build that has no NPatch setting is refused by the
build check, and a rollback reads its old data-only answer.

Phobos follows the same rule, with its launch setting as well as its data answer.
The rules part is `settings.phobos` (Phobos plays in the startup rules), and
`settings.ini.VERA.Phobos` carries the VERA.INI value a launcher copies. The part
leaves `settings.phobos` out while Phobos is off, as for a game that had no
switch; the agreed INI always names the setting. The startup changes header
names `phobos: true` when the startup rules play it, and a mode or map that turns
it on is named at the loaded match's start like Kratos. The answer itself comes
from the same rules, mode and map every player loads, so one build reaches one
answer without a new start field. A mixed room with a build that has no Phobos
setting is refused by the build check, and a rollback reads its old data-only
answer.

[RA2 Mode](ra2-mode.md) (`[VERA] RA2Mode=` or `-ra2`) is not a room rule either: each
game reads it at start, and it adds its own words to the rules digest
(`ProcessAssets::multiplayer_rules_digest`) and `ra2: true` to the rules parts, so a
player in RA2 Mode is refused in a room of Yuri's Revenge players and its game names the
setting. Its `Vera-Changes` header says `ini_roots: true`, a key lobbies and older games
already know, so nothing new is exchanged; this version's `LobbyChangeIniRoots` text
names RA2 Mode with the INI files. An older game reads no RA2 Mode and plays
Yuri's Revenge; it has another build and is refused by the build check first.

Until VERARULES.INI was retired for [new mods](modding.md#start-a-new-mod), `host_rules`
also carried the host's file as `personal_rules`. This version never sends it, and
refuses a room or a replay whose `host_rules` still has it: an older host's room is
refused at the build check before that, and an older replay plays without it and fails
its rules check. A guest of an older version is refused at the build check. The lobby
still accepts the field, so a rollback needs no lobby change; a rolled-back game reads
`VERARULES.INI` again.

### Watching

A player in VERA's online lobby can watch a match being played (VERA's; gamemd has
no such thing). The game list shows running matches after the rooms, tagged Watch,
with how many watch each out of the 10 it takes; Join on one asks the lobby to `watch`
it. Which matches the lobby lists is its rule
([lobby protocol](lobby-protocol.md#watching)). Create Game starts Watching on Live.
The host can also choose a two-minute delay or turn Watching off. The next
room uses the host's last confirmed choice in the same session. Quick Match and ranked
games always have a two-minute viewing delay.

A lone observer normally plays an AI match locally, so there is no stream for
others to watch ([above](#current-production-path)). To make it watchable, the
room must allow watching, the observer's game must advertise `Vera-Watch-AI: 1`
at sign-in, and the selected relay must have both `watch: true` and
`ordered_alone: true` in the lobby's fleet configuration.

When all three apply, the lobby sets VO2C flags bit 1
(`OrderingCertificate::ordered_alone`). The relay then orders that one source,
and the game plays through it with the usual command lead time
(`live_commands::relay_clock`). Even without a watcher, the match holds a relay
ordering room and journal, and losing the relay ends it. Desktop and browser games
advertise it; a game from before it keeps local play for a lone observer.

The lobby's grant carries the match's start, its options and a watch ticket. The
watcher's game prepares the map as a guest does and checks that its version and rules
digest are the players'. It can download a stock authored map and uses the
locally installed series for a campaign. It then joins the relay as a watcher (`live_service::prepare_watch`,
`poll_watch`): a read-only session that pulls the match's stream from its first frame,
held back by the delay. Receiving the grant ends the lobby request's wait. The map
download and relay connection each keep their own deadline. If the setup cannot
start, the game releases the watch grant with
`unwatch` and shows the failure in the lobby. A watcher only reads the stream
(relay README, "Watchers"). It loads the world as a returning player does, with no
progress reports and nobody waiting for it, and then plays the stream's frames. Until
it reaches the match's delayed present it catches up at full fast-forward speed: it
pulls archive batches back-to-back as replies arrive within the relay's archive-pull
budget, advances simulation ticks inline in passes of up to 200 ms per picture while
deferring per-tick visual/audio/replay-hash overhead, says Catching up, and keeps its
sounds off. It keeps every frame it has read rather than a returning player's
64, so a long match is read to its end before the relay forgets it, 300 seconds after
the end. It checks its world against the checksums all players reported
alike and stops with the usual message when they differ.

A relay watcher has a separate connection entry in the session roster. The roster
of playing sources still follows the admitted native nodes. Direct LAN observes
through the classic Observer House, as do classic WOL and Skirmish. A connection
watcher has no node, command source, or House and
contributes no progress, readiness, or retry vote. Every watched match starts in
Observer Mode (`Simulation::observe`): it shows the observer's sidebar (each player's
name, kills, units and money, and the time played on the credits counter), the whole
map on the battlefield, and an active tactical radar. Where only AI play, it stands in
the first observer's seat (`live_service::followed_user`) and sees the observer's
sidebar and the whole map; Tab then has no human player to follow and stays in
Observer Mode. It sends nothing in that seat either
(`Simulation::install_watcher`): the
underlying player's records are another game's to it, so their Options opens nothing and
their leaving ends the watch no more than it ends the other players' match. Tab cycles
from Observer Mode through each player still in the match, in House order, and back to
Observer Mode, also while a frame waits on the
stream (`match_runtime::watching`): online the current House only chooses this game's
view and result, so following rebuilds just the objects' owner and discovery bytes from
the history every player's game keeps (`Simulation::follow_house`), and every House
keeps its own fog in the shared world so each player view shows that player's sight,
sidebar, credits, radar, and sounds. After the last player, Tab returns to Observer Mode
with the whole map and tactical radar again. A watcher gives no orders: its input is the
camera (the arrow keys, the screen's edges, a right drag over the battlefield and a press
on the radar), zoom, Tab and Escape, and it has no chat. Escape leaves at once; the
returned transport's relay Leave ends the watcher's session. Defeat or departure of the
followed player leaves the watch active. The shared elimination result leads to the score
page and the online lobby. When every player's departure reaches the relay stream
without that result, the watcher returns to the lobby with the match-ended line.
The lobby renews a watcher's relay pass as it does a player's (`renew_watch`).

A launcher's room watches the same way, outside the game's lobby: the launcher's lobby grants
a watch ticket once the match plays and hands the game the spawn.ini of the match's source 0
with that ticket in `[Relay]` ([external launches](spawn.md#watching)). Its world stands in
source 0's seat, starts in Observer Mode with the whole map and radar (and Tab cycles
through the players and back, just like a lobby watcher), hears no House's verdict there, leaves without a score page
once the match is decided, reads the stream from its first frame, and renews its ticket by polling the launcher's match service with its watch token, which
the service answers with `watch_renewed` and nothing else; it sends that service no command. A
watcher whose connections hold every source of the match, rather than all but its own seat,
follows the first source from no seat (`sequenced::watched_source`). The relay takes up to 256
watchers a match (1,024 in all) and a delay of up to 24 hours; a watcher held back more than the
300 seconds a finished match's records stay misses the end. A game from before this refuses a
watch ticket in `[Relay]` as an invalid grant, and a relay from before it refuses the watcher, so
the launch fails with its reason; players are not affected.

Older versions and rollbacks: a game from before watching never asks for the list, its
rooms send no `watching`, and their matches are never watchable. A watcher sees only
matches of its own version, and its game refuses a start whose version or rules digest
differs (Could not start watching this match). A lobby from before watching, or rolled
back to it, answers the list with 404, which the game takes as no matches and as a lobby
that takes no `watching`: a room's options then leave it out. Before the list's first
answer a room sends it, and an old lobby refuses those options: the host's game stops
sending it, says so, and the room plays unwatched. A lobby that lists matches refused
something else, so the room keeps its Watching and the game asks for the list again; a
404 then, after a rollback, stops the room's Watching the same way. A grant that comes
after the player gave up waiting for it is handed back (`unwatch`). A relay rolled back
to before watchers refuses watch tickets: a new watch
ends in the lobby with the relay connection message, and a watcher already on it loses
its connection and returns to the lobby with the usual message.

A game that does not send `Vera-Watch-AI: 1`, such as any released before this, gets
no marked certificate, plays one person's match without the relay as before, and never
sees a match where only AI play listed. A lobby from before this marks no certificate,
so one person watching AI play plays without the relay, unwatched, and it lists no such
match. A lobby rolled back to before this will not sign a marked match's certificate
again, so that match's relay ticket eventually expires. Enable `ordered_alone`
only after upgrading the selected relay. Before a rollback, remove the field from
the fleet configuration to keep new solo matches local. Wait for existing marked
matches to end before rolling back the lobby or relay.

### Returning after a match

The accepted match owns its return to a kept LAN/WOL room, including the
guest's LAN rejoin deadline and the stock Cooperative stage chosen by
Continue. The lobby displays the current disposition and sends the emitted
join or finish requests. A stock LAN Cooperative continuation or retry
uses BC6's existing Begin, Options, Ack and Go packets. Only playing
connections vote or acknowledge. The host sends Options after resolving
assignments, then starts after one acknowledgment
from each required guest. A handoff that times out sends the existing scoped
Departure so a peer already loading the same admission releases its loader.
If the departure is lost, the next mission's loading deadline still retires
the entire continuation when a required playing connection is missing.
A rollback restores that build's return handling. Mixed builds are refused
by the room agreement before either side can enter a continuation.

### Multiplayer Campaign rooms

In a regular multiplayer room, choose another player's numbered start
(marked `+`) to share their army and credits. This also works for both
partners in Cooperative. Choosing the same country alone leaves two armies.

The campaign picker lists installed game and mod campaigns alongside
custom series. Choose the campaign, stage and difficulty. Without roles,
all players control the House named by the map’s `[Basic] Player`. On stages
with roles, the host can assign the same role to several players. They
share the role’s House and grants. Every player keeps a separate command
source, numbered in canonical player-name order. Empty seats and watchers
get no command source. Clients check the stage limits, available roles and
room capacity before building the same House bindings, rules and grants.
[Campaign authoring, local checks and setup](campaign-manifest.md)

#### Options and admission

LAN sends `ExtendedOptions { agreement, current_speed, game_speed, admissions, body }`
under the existing room scope, `SessionScope { epoch, revision }`. The guest
checks the build in `agreement` before it decodes the tagged body. The accepted
body replaces the older options for that scope.

| Field | Meaning |
| --- | --- |
| `current_speed` | Value already applied by the host. The guest applies it when accepting the options. |
| `game_speed` | Setup trackbar value. The match takes this value at launch. |
| `admissions` | Existing LAN peer admission identities. |
| `body.kind="stock"` | Stock `room` and optional `random_map` record. |
| `body.kind="campaign"` | Authored `room` and host `seed`. |

The campaign room carries `series`, `stage`, `manifest_sha256`, `map_sha256`,
`effective_map_digest`, `attempt`, `player_limit`, `difficulty`,
`playing_sources` and `carry_over`. A playing row contains `player` and `role`.
Players and watchers reconstruct from installed content. The manifest digest
covers the exact `campaign.ini` bytes or the mission list and routes built
locally for an installed series. The map digest covers the exact map
file, and the effective map digest covers the parsed map after INI includes.
The launcher compares those proofs before admitting the start.

Online, a campaign room needs a lobby that offers `campaign_rooms` (HostOptions
`campaign` in [the lobby protocol](lobby-protocol.md)). If the lobby does not advertise
this feature, host on LAN with the same installed series and matching builds.

#### Cutscenes and stage changes

Campaign controls share the existing global channel. Each record
carries a stage attempt and either the LAN room scope or the authenticated WOL
match identity. A stage abort is sent directly over that route before teardown.
This final UDP notification is best effort. A stage abort that arrives during
the outcome is retained for the result. Narrative readiness also carries the
boundary ordinal and simulation tick. The host releases the hold when the playing sources have
reported readiness for that boundary. The simulation records the resulting
scenario service inputs at the same point for diagnostic replay. Playing
clients exclude the hold from lag reporting. On an ordered WOL match that
supports shared pause, the host requests a relay pause and resumes the clock
after all playing peers acknowledge the release, or after 3 seconds. The host
leaves an existing player pause in place. The relay stops sealing at its acknowledged frontier
and continues from there without counting the stopped wall time. A connection
watcher reconstructs the scenario services locally, without playing the clips
or sending readiness, and follows the relay's sealed frontier. Frames already
sealed before the pause remain available to watchers. If the relay cannot
pause (for example, with an older relay among several or during its pause
cooldown), the frontier can advance while the players are held.

When a game leaves a hold changes how long its world stands still at that tick,
never the world: a chrono effect, which does change it, always runs to its end.
So the games need not agree on the moment, and they wait for each other only as
long as it helps the players. A player who is there, however slow their PC, has
180 seconds from the time each other game is ready; after that the others go
on. Nobody is sent back to the menu.

`MatchSession::NetworkPhase` owns the result vote and stage handoff. **Retry**
reuses the current stage’s entry record. A route uses the carry-over captured
at the end of the outgoing stage. The host prepares the next recipe after all
playing sources vote for the same option. Its preparation includes the
finished state hash and the SHA-256 of the next room recipe. Guests verify the
recipe and acknowledge it before the host sends Begin. The host collects the
Begin receipts before retiring the old transport. LAN keeps the socket,
increments the admission revision and resets reliable delivery. During
promotion it can re-ack an exact registered final receipt from the old
admission. Old gameplay and loading messages stay outside the successor’s
queues. On WOL the host keeps the old relay active for the negotiated retry
intervals so it can acknowledge retries of the last Begin receipts. A guest
that receives Begin late still has time to send and retry its receipt. The
reopened room publishes the chosen
stage and carry-over. It auto-starts only if its playing roster still
matches the voted roster. A LAN successor uses the connected playing sources
and must meet the target stage’s player limits. Departure during a LAN vote or
an expired handoff aborts it. Watcher departure leaves the quorum alone.

#### Missing players

`session::CampaignQuorum` decides for holds and the result vote whom the games
wait for and who leads. On an ordered match a playing source is absent once it
has left, or once the relay's Status has named it silent for 20 seconds without
a break ([Missing players and silence](https://github.com/YuriPlanet/vera20k/blob/main/services/relay/README.md#missing-players)).
The relay names a player 10 seconds after their last packet, so the others wait
about half a minute. The network thread of a slow PC goes on answering the
relay through a long frame or loading step, so being slow alone does not get a
PC named. Three cases do: a game stuck in one step for more than a minute, a
browser page that stands still, since it has no such thread, and a player the
others already started the match without, until their game has loaded. A
game that was itself cut off starts counting again when it hears the relay
again. A player heard again is waited for again. A direct LAN match has no
relay to say so and keeps its own reconnect dialog.

The host leads while it is not absent; otherwise the first remaining playing
source does, and sends what the host would have sent. The ready games repeat
their readiness and their vote every few seconds, so one who starts to lead
learns what the others said earlier. Whoever leads also stops the relay's clock
at a hold. Another player's game does so when nobody has within 5 seconds, and
lifts the pause of a hold whose maker is absent. The others may have left a hold
long before a returning or late player comes to it. So a game stops no clock
while its connection is gone or back for less than 5 seconds, nor once it has
told the others to go on. A lead who is back or joined late, and still more than
5 seconds behind, waits like any other player.

A returning player replays the match from where they lost it. Each game that had
stopped waiting for them tells them the last hold that is over, again and again
until the message has arrived, and one that is asked about a hold that is over
answers the same. The returning game then passes every hold up to that one
without playing its clips.

Online the vote and the handoff go on without an absent player, whoever leads.
Each step is repeated every 3 seconds to those who have not answered it, and
nobody takes back what they said, so a new lead goes on where the last one
stopped, and a player who comes back in the middle answers from where they are.
A player who was cut off earlier in the match and has not voted when the 120
seconds of the vote are over is left out too, even while they are back and
catching up. A player the relay never lost touch with ends the campaign for
everyone by choosing **Leave** or by not voting in that time. One it did lose
touch with leaves alone, and the others go on. The next stage's recipe still
names everyone who played the last one to its end: the reopened room is where
its host sees to who plays on, and it starts by itself only once they are all
back. The lobby opens the room again when the last player has finished the
match, so the others can wait there for the absent one until they are back or
the lobby lets them go after 10 minutes of silence
([lobby protocol](lobby-protocol.md)).

#### Releases and rollback

The existing build agreement refuses mixed builds before start, including when
the newer build uses the campaign options body. An older game uses the stock
room path. Rolling back the lobby removes online campaign creation if the
replacement stops advertising `campaign_rooms`. For a released lobby that
does not preserve the campaign record through start and watching, host on
LAN.

## Native behavior and deliberate bounds

The following native scheduling/reliability details apply to LAN and to the native
reliable messages online play sends through the relay as DATA; the relay-ordered
command stream above is an intentional adaptation.

- Event packets use the native layouts and persistent compression caches from
  `64B4D0`, `64B660` and `64BDD0`. The packet boundary rejects a semantic event
  without a supported raw command producer rather than inventing a wire form.
  On LAN every packet, FRAMESYNC probes included, starts with VERA's `VCM\x01`
  and a little-endian u64 command frontier within the native 558 bytes, and a
  receiver refuses one without it (`net::event_packet`). VERA's own records,
  which LAN packets and online batches carry alike, are laid out in
  `sim::command`: 0x30 paid superweapon, 0x31 bunker eject (still decoded so older
  recordings play; no input sends it), 0x32 producer cycle, and 0x33 explicit
  target-House economic order. Record 0x34 carries a client module message with
  a source byte, a length byte and a 96-byte data field. Record 0x35 carries a
  per-building superweapon launch. Record 0x36 is Move Together and 0x37 the
  planning batch. Record 0x38 carries one player's dropship loadout in a
  32-byte body: the picks, then the picks they were changed from, each a count
  and up to fifteen candidate indices. A list is positional:
  entry `k` is slot `k` (dropship `k / 5`), 255 an empty slot, 254 the map's
  fixed unit kept in that slot, 200 + n the House's initial unit n, counted
  from 0 across its dropships in order, and any value below 200 a candidate
  index. Record 0x39 has the same body and carries a player's picks while they
  still choose. 0x3A is only made while playing a CnCNet recording, for the
  random numbers a chat message drew, and no packet may hold one: the packet
  codec refuses it as an unknown record. The 0x33 body is a native House slot byte, an inner economic
  opcode byte, and 21 bytes of inner payload with zero padding.
  The event header still authenticates the issuing source. The simulation
  requires FullControl over the target. Ordinary production, placement and
  superweapon records continue to use the source's primary House. The build
  check refuses peers with older codecs before play.
- `649CA0` mirrors the local OutList before broadcasting it. Send failures do not
  undo that mirror; the reached native wait and recovery paths decide what
  happens next. Transport queues retain bytes, not gameplay decisions.
- Private and global connections share the `48C3E0` send/retry owner. Global
  admission and FIFO retirement preserve `53FCB0`, `53FF10` and `5400D0` behavior.
- Ordinary acknowledgements use the primary socket even after an alternate-socket
  receive. The native exception is the separate CDEF router connection, which is
  not implemented here.
- Raw UDP send attempts follow `7B23B0`/`7B3AA0`: hard errors retain the exact FIFO
  head; WouldBlock retires that raw attempt. The reliable owner still controls its
  retry. Portable polling supplies write opportunities in place of Win32 events.
- LAN pre/post-GO timing preserves the distinct host and guest paths, including
  conditional primary-global response-time reads and signed versus unsigned
  arithmetic. Guest GO completion gives the primary global channel its separate
  timing. After gameplay peers are installed, `52EA18`/`52EA4F` select independent
  private and primary-global retry intervals. An online match takes both from its
  players' pings, so between players close to each other a message can be given up
  before its receipt is back. A campaign's holds and votes wait for receipts. So
  there a primary-global message is sent again after a quarter of a second at the
  earliest, and given up after about 10 seconds at the earliest.
- The initial successful player barrier resets response history through the
  shared `48BAA0` owner. This preserves pending traffic, original send timestamps,
  sequence counters and receive history. WOL's periodic reset scheduling and its
  additional channels remain outside the current LAN path.
- Ordinary waits use the private response maximum from `542450`; primary-global
  acknowledgement history is excluded. The native optional extra channel at
  manager `+50` remains an unimplemented dependency.
- The LAN application message's name field holds 19 bytes and a terminator. An
  online name may be 24 characters, so VERA writes the first 19 bytes of a longer
  name and receivers match a sender by that same prefix (together with its
  endpoint, as before). LAN names are at most 19 and travel unchanged.
  A match chat line from an endpoint in the roster shows under the name and
  colour the room admitted for it, so a longer online name arrives whole. On a
  relay match, whose sources the relay authenticates, no player can speak as
  another. On LAN or a direct spawn a sender at an endpoint outside the roster
  (a rebound address, or a second socket) still shows the packet's own.
  A LAN name is the saved player name's bytes: gamemd copies them into each packet
  (`5DC6A6`) and shows them one byte to a character (`735120`), so every player,
  the sender too, sees the same name, and a name beyond ASCII shows as its bytes.
  The packet is unchanged. Older builds on Windows sent other bytes for such a
  name than they used themselves, so a game they hosted could not be joined;
  different builds meet only in the lobby, where such a name now looks different.
- A player's colour travels as the number the lobby lists it under: 0 to 7 for
  gamemd's eight, 8 for an observer and 9 to 30 for VERA's
  [extra lobby colours](skirmish-colors.md). The LAN fields and the online slot
  already carried that range, so no packet changed, and a room keeps each colour to
  one player while it lists at least as many colours as it has players.
- LAN chat in the lobby and setup rooms carries gamemd's fixed chat colour,
  `0x0000F0F0` (`5DE360`), not the player's colour number; match chat carries the
  number, and co-op's score screen the fixed colour. Different builds meet only in
  the lobby, where older ones already sent the fixed colour; they show others'
  lines as `name: text` and their own lobby lines twice. The packet is unchanged.
- Setup Back retains transport history within a lobby visit. A fresh post-match
  visit resets queues, sequence history, observations and lobby timing while
  retaining the portable socket bindings. A returning guest waits for the
  admitted host's discovery ID. Same-named games keep their own advertisements.
- The lobby lists at most 64 advertised games and keeps at most 256 player
  observations, and at most 4 games and 8 observations from one IP address.
  While a list (or an address's share) is full, a new sender is ignored until a
  listed one stops sending and expires; listed rows keep refreshing.

### Dropship loadout phase

A match with a dropship loadout opens with a loadout phase, online, on LAN and
offline alike. Frames, the sync checksum and the network exchange run as
always, but the frame runs only its command steps and Queue_AI: no trigger
poll, no Logic, no House update. The phase reads `[General] DropshipWait`,
`DropshipCountdown` and `DropshipStartCountdown` from the agreed rules. Its
clock adds each frame's length, in whole milliseconds, at the match's agreed
rate, so every peer reads the same time from the same frames. A match that runs
below that rate, as when a relay slows for a late computer, makes the countdown
longer in real time, never shorter.

While a player chooses, their client sends a 0x39 draft record on the next
frame after each change. A 0x38 record accepts the picks and spends the money.
The players are ready when every human House still in the match, and not lost
to a broken connection, has sent its 0x38 record, or when the countdown has
run: the match then accepts the last draft of each of the others on that
frame, so no client has to send anything in time. The last draft of a House
whose player left or lost the connection is accepted on the next phase frame.

On an ordered match a player can drop out and keep their place. So the client of
a player who still chooses also sends a 0x39 record every 5 seconds in which both
lists hold the picks made so far. It changes nothing, and the match does not count
it among the records heard from that sender; it only shows that the player is
there. Once at least one House is ready and none of the others has sent such a
record for 30 seconds of the phase, those count as ready with their last drafts.
For one that has sent none yet, as a PC still loading, the 30 seconds count from
the start of the phase. Where no game sends these records (offline, on direct LAN
and in older recordings) the countdown alone decides.

`DropshipWait=All` lifts the time limit only while one player chooses alone.
The phase closes `DropshipStartCountdown` seconds later, and every peer enters
the battle on the same frame. On closing, the trigger timers, the
Houses' start timers, the crate timers, superweapon charges and buildings' cash
timers are delayed by the phase's length, and the elapsed-time trigger event and VERA AI count from the battle's first
frame, so the battle times them as if the phase had not been. VERA AI and
modules start with the battle. Residual: ore and ice growth, fog regrowth and
client-module timers count the phase. The phase itself refuses no other
command: the loadout screen keeps the player from giving any, and one that a
changed client sends runs alike for every peer.

Both records carry two pick lists of 16 bytes: the player's picks, and the
picks they were changed from. Players who share a House send records for the
same loadout, so a record applies only what differs between its two lists to
the House's picks at that frame: a teammate's changes that the sender had not
seen yet stay, a unit whose slot a teammate took goes to a free one, and new
purchases are paid for after the units already there. The first 0x38 locks the
loadout, whoever sent it. The match counts the records it has heard from each
sender, so a client knows when its own have arrived and shows the House's
picks again. A House that another player still controls stays, still choosing,
when one of its players leaves or is lost.

The phase and the drafts are in the saved game and the sync hash; a replay
plays them from its records. A record outside the phase, a draft from a player
who has continued, and any record of an observer House are refused. Observer
Houses and live watchers never choose a loadout, are not counted as loadout
players and do not hold the phase open; they, and a replay, show every
player's picks in an overlay over the match.

### Dropship loadout compatibility

The build check refuses a mixed room before play, so an older peer never
receives these records and never meets the phase. Rolling back the feature
removes the loadout screen and the phase again; a map's dropship team then
arrives as an ordinary one, empty.

## Reproducible validation tools

The `tools/storage_oracle/lan_*` harnesses execute original instruction slices
for the packet, checksum, queue, timing and message controls their Rust tests
consume. Metadata states the input boundaries and substitutions. These small
corpora establish only their covered cases.

The `lan-live-host` and `lan-live-guest` shell-capture targets drive independent
App processes through the ordinary LAN service and gameplay frame boundary.
They require isolated mutable copies of the retail game directory, each with a
`.vera20k-lan-capture-root` containing `VERA20k isolated shell capture fixture`
followed by a newline. Set each process's `RA2_DIR` to its own copy and keep its
own `VERA.INI`.

The single-process `lan-*` targets (listed in
`src/app/diagnostics/shell_capture/movies/lan.rs`) enter Main Menu Network and the
real BB/BC/BD handlers; declared service events stand in for the remote side:
discovery, admission, host options, readiness, map reports and completion. They
write LAN and MultiPlayer preferences, so give them an isolated `RA2_DIR` and a
`[Paths] SettingsDir` outside it, never a player's profile. The WOL persona
targets (`wolinfoMD.ini`) write into that settings directory only when it holds the
same marker. The `lan-*-loading-first` targets stop at the network
loading boundary, while `lan-host-abort-return` and `lan-guest-abort-return` go on
through pause, Abort and the queued EXIT back to the LAN lobby.
`lan-0xbb-join-denied` and `lan-0xbb-join-denied-return` answer a real Join with
reason 1; `lan-0xbb-join-timeout-return` sends no answer and waits out the normal
600 × 16 ms join timer.

After building the normal app with `--profile fast`, run the host with
`--shell-capture lan-live-host --width 800 --height 600 --cursor-x 400
--cursor-y 300 --output <new-host-directory> --lan-bind 127.0.0.1:32100
--lan-peer 127.0.0.1:32110`. Run the guest with `lan-live-guest`, a separate output
directory, and the bind/peer endpoints exchanged. The output manifest's
`lan.rounds[n].runtime.native_checksums` records per-frame checksums for each
round. The live targets drive real Move/Stop input, results, a rematch in the
host's reopened room and Main Menu return across two games.
For a process-state comparison, give both peers `--lan-isolation-seed 73`
and the host `--lan-map XMP03T4.MAP`. This fixes the seed, countries, colors and
start positions across both rounds and skips the separate observer-seat exercise. Compare
the accepted launch, startup receipt and committed frame checksums; any input
timing differences still need to be reconciled before attributing a difference
to retained state.
The host can add `--lan-prior-map <history-map>` to play a different first map.
The second round still uses `--lan-map`. Each round records `setup_catalog`
before loading and `gameplay_rules` afterward, so the comparison can confirm
that the history changed the first world and that its choices were then cleared.

`sim-bench --state-isolation-report <new.json> --map XMP03T4.MAP --seed 73
--client-timing --isolation-mode wol --isolation-humans 1 --computers 1`
provides the complementary headless comparison. Run it in separate processes,
first without a history, then with one or more `--prior-map <map>` arguments.
Equal `target` values cover the Rules owner, world construction and every
recorded simulation frame for that fixture. This does not cover app input or
the network transport.

The `lan-live-timeout-host` and `lan-live-quit-host` targets pair with
`lan-live-failure-guest` on the same endpoints. That guest plays the shared 300-frame
prefix and then exits without leaving, so the host meets a real peer disappearance
and either lets the connection time out or Quits from the wait dialog.
This loopback example alone does not establish separate-machine or scale coverage.
Normal players do not need these diagnostic flags. Validation results belong in
the task's validation records, not the tree.

The `online-live-host` and `online-live-guest` targets play a match in a VERA room on
the deployed lobby and relay (`VERA20K_LOBBY_URL` names another HTTPS lobby, such as a
staging one). They take the LAN pair's window,
cursor and output flags and isolated copies, but no `--lan-*` option. The host takes
`--online-account <host>`, a name that leaves room for `'s_game` in a 24-character
room name; the guest takes `--online-account <guest> --online-host <host>`. They play
two players for 7,200 frames, and `--online-frames N` changes the count. More than two
players (`--online-players N` on every process, one guest process for each further
account) also needs `--online-simple-input` or `--online-mass-input`.
`online-live-timeout-host` and `online-live-quit-host` pair with
`online-live-failure-guest` as their LAN namesakes do, except that this guest writes
`<output>.prefix.json` after the shared 300-frame prefix and then stays in the match:
kill its process by hand to make the peer disappear. `lan-live-desync-host` with
`lan-live-desync-guest` expects the desync box once the `lan-fault-proxy` tool between
them damages a FRAMEINFO checksum past the shared 300-frame prefix. The parser's
errors give each target's option rules. A launcher's
match (`vera20k -SPAWN`) on loopback, played directly, through a local relay or with
browser players, runs from `tools/spawn/run.sh direct|relay|browser`
([its README](../../tools/spawn/README.md)).

The `lan-battle-host` and `lan-battle-guest` targets use the same isolated setup
and endpoints. Both select Americans through setup, deploy their AMCV (host D
key, guest self-click), and produce a GAPOWR. The input driver holds, resumes,
cancels with a refund check, then builds and places a fresh product while
retaining its paid identity. Both clients must observe both completed power
plants. The manifest retains 7,200 frame checksums and the observed production
actions. This is a bounded opening check with a 300-second default diagnostic
budget; simulation timing and network timeouts still belong to production.

The `lan-live-coop-host` and `lan-live-coop-guest` targets use the same setup.
The host uses the Soviet co-op campaign through Choose Map; both players take
B6 Observe at native frame 150, BC6 opens on both after the lost mission, both
press Continue, and the retried mission must run 90 frames over the same LAN
admission. The manifest's `lan.cooperative` records the BC6 result and the
retried startup. `lan-live-coop-saved-host` replaces the host's Soviet row with Use Saved
Campaign; seed its settings folder with a `coopsave.ini` section for the pair
(`LiveHostLiveGuest`), and both players load the saved stage's map.
`lan-live-coop-final-host` and `lan-live-coop-final-guest` start from a section whose
`CurrentMap` is the campaign's last stage: at native frame 150 both processes flag every
human House to win, BC6 offers only Quit, both press it and the campaign-end dialog
`0xBC7` opens. The host stays on it; the guest presses Continue back to the lobby.
The `online-live-coop-host` and `online-live-coop-guest` targets play the same campaign
in a VERA room on the deployed lobby and relay. Each
takes `--online-account <name>`; the guest also takes `--online-host <host name>`. The
host uses the Soviet row through Choose Map and the guest joins. At native frame 150
both flag every human House to win, both press BC6's Continue, and the kept room comes
back on the next stage with no `TXT_SAVE_CAMP_AVAILABLE` line in either setup's chat;
the host starts it and it must run 90 frames. The manifest's
`lan.cooperative` records the BC6 result, the room's next map and its startup.

The `online-live-watch` target checks [watching](#watching) from a third account. It
takes `--online-account <watcher>` and `--online-host <host name>`, both required, and
refuses every other online option: the host's match sets the rest. From the settled
online lobby it waits, with only the game's own 5-second list poll, until the watch
list shows a running match whose players include the host, then selects that row and
presses Join. The grant, the map and the relay's stream must bring it into the match
as a watcher in Observer Mode with the whole map revealed. It records whether
the game was catching up and the frame where it reached the delayed present, then
requires 300 more frames without a stop: a desync's "Scenarios do not match." or a lost
relay's message fails it. It presses Tab until it is back on the observer's sidebar,
which must pass at least two players; only the observer's sidebar may show the whole map. A right drag from the battlefield's middle must then
move the view within 10 seconds (it turns left halfway, for a view already at the
map's right edge), then Escape must return it to the online lobby, and it leaves for
the Main Menu.
Run it beside `online-live-host` and `online-live-guest` for two other
accounts. Set their `--online-frames` so the match lasts through the list poll (up to
5 seconds), the granted viewing delay and 300 frames after the watcher catches up.
To see catch-up on a two-minute stream, join more than two minutes into the match.
The host's room must allow watching. Quick Match games
(`--online-quick-match` on both) can always be watched. The manifest's `lan.watch`
records the match, the grant's delay, whether catch-up was seen and the frame it ended,
the frames played after it, the views Tab went through, how far the right drag moved
the view, and the exit route.

The `lan-live-desync-host` and `lan-live-desync-guest` targets use the isolated setup
of `lan-live-host` and `lan-live-guest` and check that a checksum mismatch ends a LAN
match as in gamemd. After the shared 300-frame prefix each writes
`<output>.prefix.json` and waits for its peer's damaged FRAMEINFO checksum; each must
then get the out-of-sync dialog, press Stop and come back to the settled LAN lobby. The
`lan-fault-proxy` tool does the damage and is absent from game builds; build it with
`python -m tools.cargo_run -- build --profile fast -p vera20k-core --features
test-support --bin lan-fault-proxy`. Start it first with `--host-proxy
127.0.0.1:32120 --guest-proxy 127.0.0.1:32130 --host 127.0.0.1:32100 --guest
127.0.0.1:32110 --timeout 1800`, then the host with `--lan-bind 127.0.0.1:32100
--lan-peer 127.0.0.1:32130` and the guest with `--lan-bind 127.0.0.1:32110 --lan-peer
127.0.0.1:32120`, so each player reaches the other only through the proxy. Once both
prefix files exist, write `ARM` and a newline to the proxy's standard input: it then
flips one bit of the checksum in the next command-free FRAMEINFO each way and passes
every other datagram unchanged. Write `STOP` after both captures finish. The proxy
prints one JSON line per step on standard output, and exits with an error if armed
before it has seen both players past frame 300.
