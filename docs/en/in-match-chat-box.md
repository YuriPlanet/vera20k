# In-match chat box

An experimental VERA feature. In the original game, chat and system messages
share the message area at the top left of the battlefield, and you type into a
single line there.

To turn it on, open **Options → General → Experimental** and tick **New chat
box**. That puts a chat panel at the bottom left of the battlefield in every
match. It is off by default, applies only on your own screen, and is saved with
your other options. An online lobby can also turn it on for its own matches
(see [below](#turned-on-by-a-lobby)).

The settings are saved as:

```ini
[VERA]
ExperimentalMaster=yes
ChatBox=yes
ChatBoxTopLeft=system   ; system (default), classic or hidden
```

## Looks

The box has four states:

- **Closed.** The lines of the last 20 seconds sit above the **Chat** button,
  drawn without a backing. A long line shows whole, and older ones make room for
  it. Beside the button, a prompt shows where Enter will send:
  `[All] (press Enter to chat)`.
- **Idle.** Once no line has been on show for 6 more seconds, the box fades out
  and draws nothing. Battlefield clicks pass straight through it.
- **Open.** Hovering over the box, clicking **Chat** to pin it, or typing
  opens it. Open, it shows framed tabs above a history panel:
  **All**, **Allies**, **PM** and **System**. The selected tab is gold. Any
  other tab with unread lines gets a small gold dot.
- **Typing.** The input gets a gold border. A label in front of it shows where
  the line goes: a green `[All]` or `[Allies]`, or a violet `[name]` for a PM.

Each line starts with your local time (`00:51`). Player names are in their
player colour, and clicking one starts a PM to that player. Allied lines carry
a green `[Allies]` tag. PMs are violet, `(name) text` for a received PM and
`(to name) text` for a sent one. System lines are gold.

The box can take typing only in a network match (LAN or online). In a skirmish
or campaign it only shows lines, and its button reads **Messages**. There,
Enter still opens the original top-left chat line.

## Reading older lines

The open box keeps the last 200 lines. Turn the mouse wheel over it to scroll
back; while you type, Page Up and Page Down do too. What you are reading stays in
place when new lines arrive. The scrollbar on the right shows where you are: drag
it, or click above or below it to move by a boxful. Sending a line, picking
another tab or letting the box close takes you back to the newest line.

## Muting a player

Right-click a player's name in the open box for a menu with **Private message**,
**Mute** and, in an online match, **Add friend**. A click elsewhere or Escape closes it.

**Mute**, or `/mute name`, stops their chat and PMs, and the sound with them, for
the rest of the match. Lines already in the box stay. Pick **Unmute** in the same
menu or type `/unmute name` to undo it. The player is not told. Online,
`/mute name` also works on someone outside the match who pages you.

**Add friend** puts the player on your buddy list, the same one as **Add Buddy** in
the online lobby. A line in the System tab says whether it worked: the lobby can
refuse, for example for a guest. It is not offered to a guest, for a player with an
assigned guest name such as Guest01234, or for someone already on the list.

## Tabs and where a line goes

| Tab | Shows | Enter sends to |
| --- | --- | --- |
| All | everything players say, PMs included | everyone |
| Allies | allied chat | your allies |
| PM | private messages | the player you last messaged, or else the last one who messaged you |
| System | game and chat box notices | nothing: the tab is read-only |

Pressing Enter to start a line while the System tab shows takes you back to the
last tab that takes text.

## Commands

- `/w name text`: a PM to `name`. The label switches to `[name]` as soon as the
  name is typed. `/whisper`, `/pm`, `/msg`, `/tell` and `/page` do the same.
- `/r text` or `/reply text`: a reply to the last player who sent you a PM.
- `/mute name` and `/unmute name`: see [Muting a player](#muting-a-player).
- `/pause` and `/resume` (as the whole line, to everyone) work as before.

A reply goes to the player you began it for, even when someone else sends you a
PM while you type.

If a line can't be sent, it stays in the input and a notice explains why: no
such player, no name after `/w`, nobody to reply to, a PM to yourself, or two
players with the same name.

## On a touch screen

In a network match, a line from the touch controls' **Chat** button goes where
the box's prompt says and can use the commands above. So does one typed after a
long press on the message area ([Android](android.md#touch-chat)). If such a
line can't be sent, the notice explains why, but you have to type it again. The
box gets the line only when you send it, so there `/r` answers whoever sent the
last PM by then; `/w name` always reaches the player you name.

## PMs outside the match

In an online match, `/w name text` to a name that is not in the match is sent
as a page through the online service, as the Page dialog sends one. A page that
arrives during a match lands on the PM tab, where you can answer it with `/r` or
by typing on that tab.

On a LAN there is no such service, so a name that is not in the match gets the
"No player named …" notice.

## Turned on by a lobby

An online lobby can list `chat_box` in its sign-in `features`
([lobby protocol](lobby-protocol.md#chat-box)). In that lobby's matches the box is
on even when you haven't ticked it, and the **Top-left messages** choice still
applies. LAN, skirmish and other lobbies keep your own setting.

## The top-left message area

**Top-left messages** (`ChatBoxTopLeft=`) decides what the original area still
shows while the box is on:

- **System only** (default): game messages and the chat box's own notices,
  while chat goes only to the box.
- **Classic (everything)**: chat as well, as without the box.
- **Hidden**: nothing. The box carries every message.

The box's System tab keeps every system message, whichever you choose.
