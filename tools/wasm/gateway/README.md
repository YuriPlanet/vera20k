# Browser network gateway

[English](README.md) | [简体中文](README.zh-CN.md)

This optional service forwards `/game/primary` and `/game/alternate` binary
WebSocket messages to the UDP relay each browser's grant names, when that relay
is on its list. One message is one unchanged datagram, and each WebSocket owns a
separate connected UDP socket. It does not interpret game packets, issue
credentials, acknowledge commands or implement retries. The original lobby, relay
and desktop clients require no changes.

Use Node.js 22 or newer. Dependencies are private to this directory:

```sh
cd tools/wasm/gateway
npm ci
VERA_RELAYS=203.0.113.1:5000,198.51.100.2:5000 \
  VERA_WEB_ORIGIN=https://game.example.com npm start
```

`VERA_RELAYS` is required: every relay address of the lobby's `RELAYS` setting, as
comma-separated IPv4:port or hostname:port. Each game WebSocket names its grant's relay in its
path (`/game/primary/203.0.113.1:5000`), and the gateway forwards it there only
when that relay is listed or the lobby names it (below); any other path is refused
with 403, so browsers cannot reach other destinations. The lobby gives browser players
its setting's relays without asking the gateway, so list a relay that setting adds in
the same deploy, or its browser players fail relay admission until the gateway next
reads the lobby's relays.
A relay the lobby's `RELAYS` names by hostname is listed the same way, as
`relay.example.org:5000`. The lobby's grants carry the IPv4 address it resolved, so
the gateway resolves each listed hostname at start and every minute and admits the
addresses it finds. A failed lookup keeps the addresses admitted before it. When a
name moves, the address it left stays admitted for two hours, so a running match can
still reconnect there. A game path that names the hostname itself is refused.
With `VERA_GATEWAY_KEY` set (below), the gateway also forwards to the relays the lobby
names, so a relay an operator adds while the lobby runs needs no gateway deploy. At
start and every minute it sends the lobby `POST /v1/gateway/relays` with the addresses
it forwards to now, under that key and naming no player, and admits each address in
the answer: every relay the lobby knows, those still in testing and paused ones too.
The lobby gives a browser player an added relay only once the gateway has named it, so
the gateway reads again at once when an answer brought it a new address. It names no
address it will stop forwarding to within three minutes, as long as the lobby goes by a
read. It admits only public unicast IPv4 from the lobby, no private, shared, loopback,
link-local or benchmarking address (a loopback HTTP lobby may name loopback relays). For
a relay added by hostname the lobby names the address it resolved, so such a relay is
wherever the name's owner points it. A failed read keeps what was admitted and
is tried again after 5, 10, 20 and 40 seconds, so a gateway that just restarted soon
tells the lobby what it forwards to. A relay the lobby stops naming stays admitted for
two hours. That path is the gateway's own: it refuses it from browsers, and the lobby
refuses any request that names a player's address. The lobby assumes one gateway per
key, going by the last read.
A browser bundle from before relay paths opens `/game/primary` and
`/game/alternate` alone. To keep pages loaded before an upgrade playing, set
`VERA_LEGACY_RELAY` to the one listed IPv4:port relay those bundles were served by; the
gateway then forwards the bare paths there. Unset, they get 403. Remove it once
no such page can still be open.
`VERA_LOBBY_URL` defaults to `https://lobby.vera20k.org`. It must be an HTTPS
origin. `/v1/*` forwards the existing method, path, Authorization, the headers a
game signs in with (`Vera-Version`, `Vera-Build`, `Vera-Quick-Match`,
`Vera-Host-Handover`, `Vera-Watch-AI`, `Vera-All-Games`, `Vera-Password-Watch`,
`Vera-Relay-Federation`, `Vera-Language` and `Vera-Changes`) and body without JSON
conversion, following redirects or replaying requests. It preserves the upstream
status and body. `VERA_WEB_ORIGIN` is required: the origin of every site that serves
the game, comma-separated (`https://game.example.com,https://www.example.org`), each
exactly as the browser sends it, so `www.` and a port count. CORS permits only those
origins, each answered under its own name, GET/POST and those headers with
Content-Type. Ambient cookies are not forwarded. Deploy a gateway at least as new as
the browser package it serves: an older one refuses a newer package's sign-in headers
at its CORS check, and that sign-in fails.

The gateway forwards `Vera-Relay-Federation: 1` only when the game sends it.
An updated browser game can share a match with players on other relays. Its
WebSocket still connects to its own relay. Older browser packages keep their
matches on a single relay until the site updates the game and players reload.

The lobby keys its per-network limits on the requesting address, which for
proxied requests is the gateway's. To give each browser player its own limits,
set `VERA_GATEWAY_KEY` to the lobby Worker's `GATEWAY_KEY` secret, a random string
of at least 32 characters (`openssl rand -hex 32`). The gateway then names each
player's address (the socket peer, or `VERA_CLIENT_IP_HEADER`) with the headers
[the lobby protocol](../../../docs/en/lobby-protocol.md) defines for it. Unset, every
browser player shares the gateway's address and limits, and the gateway reads no relays
from the lobby. The lobby then cannot tell its players from others and may give them a
relay added there, which the gateway does not forward to, so add no relay to a lobby
whose gateway holds no key.

The browser's `WS_PROXY_URL` is compiled into its `wasm-net` build, defaulting to
`wss://wss.vera20k.com`. An external launch overrides it for its match with
`[Relay] GatewayUrl` in `spawn.ini`. Either way the relay comes from the match's
grant, so that gateway must list it. Deploy a TLS reverse proxy at that origin and
forward `/game/*` with WebSocket Upgrade and `/v1/*` to this process. Set
`VERA_CLIENT_IP_HEADER` to the header that proxy writes with the browser's address
(for example `cf-connecting-ip`, or `x-forwarded-for`, whose last entry is used);
never set it when clients can reach the gateway directly. It is required behind
any proxy that does not connect over loopback, such as one on another host or in
a container: without it every player counts as the proxy's network for the
limits below. Preserve the browser Origin header; allow at least
70 seconds before an idle WebSocket timeout. The Node server binds
`127.0.0.1:8788` by default (`HOST` and `PORT` can override it). It serves no static
game files. The static site and gateway may be hosted separately.

LAN signaling is off by default. `VERA_LAN_SIGNAL=1` enables `/lan/signal` for
`wasm-lan` builds: it groups browsers by public address, assigns virtual IPv4s
and forwards WebRTC descriptions and candidates within the group; game datagrams
never pass through it. Behind a reverse proxy, route `/lan/*` WebSocket Upgrades
here; groups use the address from `VERA_CLIENT_IP_HEADER`. `VERA_LAN_STUN` optionally lists
comma-separated `stun:` URLs for networks that hide host candidates; TURN is
rejected. Limits are in `signal.mjs`: 256 connections, 16 members per group,
16 KiB messages and 64 incoming messages/Pings per second per connection.
JSON, Ping and Pong writes check queued output against 256 KiB per recipient
and 1 MiB across signaling connections, including a frame-header allowance.
A write that exceeds either budget retires its recipient through ordinary
member cleanup. A refused welcome never announces a join. A departed browser's
virtual address is held for two minutes, until its peers have dropped it; only
a signaling reconnect that asks for it back gets it.

Local development can use `VERA_WEB_ORIGIN=http://localhost:8000`. An HTTP lobby
requires both `VERA_ALLOW_LOCAL_HTTP=1` and a loopback lobby origin, for example
`VERA_LOBBY_URL=http://127.0.0.1:8790`. Remote HTTP is rejected. The browser must be
compiled with a matching local `ws://localhost:8788` proxy origin for this setup.

Game datagrams are authenticated per hop but not encrypted: the gateway carries
players' commands in plain text, and its HTTP proxy handles the lobby bearer and
responses holding tickets and packet keys. Treat the gateway as trusted lobby
infrastructure; do not log headers, bodies, tickets, keys or relayed datagrams.
It needs no relay signing key and no retail resources. WS Origin checks supplement
existing relay authentication; they do not authenticate arbitrary non-browser
clients.

Transport limits are defined together in `server.mjs`: 256 WebSockets, 128 pending
HTTP exchanges, 64 KiB request and 1 MiB response bodies, 2048-byte messages,
256 queued UDP packets / 256 KiB, and 1 MiB pending WS output. One network (an
IPv4 address, or the IPv6 /48 around one, as the lobby counts its shares) holds
about a tenth of each: 24 WebSockets, which is 12 players since each opens two,
and 12 HTTP exchanges; past them an upgrade gets 403 and a request 503. With
`VERA_CLIENT_IP_HEADER` set, a request without that header is refused (403);
without it, a loopback peer (a proxy connecting over loopback, or local tests) is
not counted. Each connection may pass up to 2048 combined
incoming/outgoing datagrams per second from a 16384/second aggregate shared
max-min fairly: each one-second window reserves for
every connection what it attempted in the previous window, up to an equal share,
and traffic past a reservation uses only unreserved budget. A datagram over budget
or behind a full queue is dropped, as UDP would lose it; the connection stays open
and only the original game protocol decides recovery. Text, empty or oversized
messages close the transport. Messages also have bounded fragmentation and
buffering. HTTP responses use stream backpressure and a 12-second absolute request
deadline.
Socket shutdown releases queues and the UDP port.
Pong replies to a client's Pings have a separate fair allowance of 64 per second
per connection and 1024 per second shared across game connections; a Ping past it
closes that transport through normal cleanup. Pongs and the gateway's own heartbeat
Pings must also fit the 1 MiB WS output queue, including a frame-header allowance,
or the slow transport closes. The heartbeat is not charged to the shared allowance,
so other connections cannot spend a quiet player's heartbeat, and control frames
never spend game-datagram credit. The 30-second WS Ping/Pong
heartbeat never changes game readiness, tickets or Leave semantics.

The pinned `ws` version includes the upstream fixes for
[fragment memory exhaustion](https://github.com/websockets/ws/security/advisories/GHSA-96hv-2xvq-fx4p)
and [close reason memory disclosure](https://github.com/websockets/ws/security/advisories/GHSA-58qx-3vcg-4xpx).
The implementation uses the documented
[ws 8.22.0 limits](https://github.com/websockets/ws/blob/8.22.0/doc/ws.md)
and [connected UDP semantics](https://nodejs.org/api/dgram.html#socketconnectport-address-callback).

Run `npm test` for real HTTP and WS/UDP integration tests. They cover byte and
packet preservation, separate stable source ports and release, proxy limits and
admission failures. They do not establish authenticated gameplay, browser/native
simulation convergence or the 30-player / 20,000-unit performance target.

### Admin relay checks

The lobby can check a registered relay through its normal primary game route.
For this server-to-server WebSocket only, an upgrade without an Origin needs
a fresh, path-specific HMAC in the Vera-Relay-Probe header under the shared
gateway key. The gateway checks the timestamp within 30 seconds. The usual
relay allowlist and traffic limits apply. Browser origins are unchanged.
The lobby sends a short-lived game probe and checks the signed reply. It
creates no match and contributes no player network to the go-live decision.
