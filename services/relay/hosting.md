# Hosting a relay

A relay carries the game traffic of online matches. The lobby gives each match a
relay near its players, so a relay in a new region gives the players there a
better connection. This guide sets up a relay that a lobby admin has added on the
admin dashboard's Relays view, on a Linux server, and keeps it running.

A person or an AI agent can follow it as written: do the steps in order, and go on
only when a step's check passes. How the relay works is in the
[README](README.md).

## For AI agents

- Run only the commands written here, in order. When a check fails or a command
  errors, stop and tell the person what you saw.
- Change no firewall rule other than opening UDP port 5000, and leave SSH and
  other services alone.
- Never ask for, read, print, copy or store the relay key, and never open
  `/etc/vera20k/relay-ticket-key`. Step 4 is the person's: hand it over and wait
  until they say it is done. If the key appears in the conversation anyway, tell
  them it needs replacing ([A new key](#a-new-key)).

## What you need

- **A Linux server with systemd and a public IPv4 address.** The official relays
  run Ubuntu 24.04 LTS on x86-64, and the commands here are for it. The relay
  needs little: one CPU core and 1 GB of memory are plenty, as its service is
  capped at 384 MB. It keeps the records of the matches in play on disk, at most
  8 GB of them.
- **From the admin who added the relay:**
  - the **address** they entered: this server's public IPv4 address, or a
    hostname that points to it, with port 5000, such as `203.0.113.10:5000`;
  - the **commit** to build, the one the official relays run;
  - the relay's **key**: 64 hexadecimal digits that the dashboard shows once,
    when the relay is added. It goes in one place only, the key file of step 4.
    If someone else is the admin, get it from them when you reach that step.

These steps are for Linux with systemd. The relay builds on other systems too,
but this guide covers only Linux.

## 1. Prepare the server

Check that the server's clock is synchronized:

```sh
timedatectl
```

Check: it shows `System clock synchronized: yes`. A player's ticket lasts at most
five minutes, so a relay whose clock is off by minutes turns players away. If it
shows `no`, run `sudo timedatectl set-ntp true` and check again a minute later.

In your cloud provider's firewall, allow UDP port 5000 in from anywhere. Keep SSH
open only to your own address, as for any server. If the server's own firewall,
ufw, is active (`sudo ufw status` shows `Status: active`), open the port there
too:

```sh
sudo ufw allow 5000/udp
```

## 2. Build the relay

The relay is built from source at the commit the admin gave you:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config git curl ca-certificates
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
git clone --filter=blob:none --single-branch --no-checkout https://github.com/YuriPlanet/vera20k.git vera20k-relay
cd vera20k-relay
git checkout --detach <commit>
cargo build --locked --release -p vera20k-relay --bin vera20k-relay
```

Check: `git rev-parse HEAD` starts with the commit the admin gave you, and
`target/release/vera20k-relay` exists.

The source takes about 650 MB of disk. The build takes some minutes and more
memory than the relay itself. If it
stops because the server ran out of memory (`signal: 9, SIGKILL`), add 4 GB of
swap, which lasts until the next reboot, and run the `cargo build` line again:

```sh
sudo fallocate -l 4G /swapfile
sudo chmod 600 /swapfile
sudo mkswap /swapfile
sudo swapon /swapfile
```

You can also build on another Ubuntu 24.04 x86-64 computer and copy
`target/release/vera20k-relay` and `services/relay/vera20k-relay.service` to the
server, at the same paths under a folder there.

## 3. Install it

In the `vera20k-relay` folder of step 2, or the folder you copied the two files
into:

```sh
sudo useradd --system --no-create-home --shell /usr/sbin/nologin vera20k-relay
sudo install -m 0755 -o root -g root target/release/vera20k-relay /usr/local/bin/vera20k-relay
sudo install -m 0644 -o root -g root services/relay/vera20k-relay.service /etc/systemd/system/vera20k-relay.service
sudo install -d -m 0700 -o root -g root /etc/vera20k
sudo systemctl daemon-reload
```

Ubuntu restarts services by itself after some updates, and a restart ends every
match on the relay. This keeps it from restarting the relay, which you then
restart at a quiet moment yourself ([Updating](#updating)):

```sh
sudo install -d -m 0755 /etc/needrestart/conf.d
printf '%s\n' '$nrconf{override_rc}{qr(^vera20k-relay\.service$)} = 0;' | sudo tee /etc/needrestart/conf.d/vera20k-relay.conf
```

Check: `id vera20k-relay` shows the user, and `systemctl cat vera20k-relay` shows
the service.

## 4. Install the key

A person does this step, in a terminal on the server, never through an AI agent.
The command asks for the key without showing it, checks that it is 64
hexadecimal digits and writes it to a file only root can read. Paste the key the
dashboard showed and press Enter:

```sh
sudo bash -c 'umask 077; read -rsp "Relay key: " key; echo; [[ $key =~ ^[0-9a-fA-F]{64}$ ]] || { echo "Not 64 hexadecimal digits. Nothing was saved."; exit 1; }; printf "%s\n" "$key" > /etc/vera20k/relay-ticket-key && echo "Key saved."'
```

Check: it says `Key saved.`, and `sudo stat -c '%a %U' /etc/vera20k/relay-ticket-key`
shows `600 root`. The key is on no command line and in no shell history.

## 5. Start it

```sh
sudo systemctl enable --now vera20k-relay
systemctl status vera20k-relay --no-pager
sudo ss -ulpn 'sport = :5000'
sudo journalctl -u vera20k-relay -n 20 --no-pager
```

Check:

- `status` shows `active (running)`;
- `ss` shows `vera20k-relay` on `0.0.0.0:5000`;
- the log shows `VERA20k relay listening on 0.0.0.0:5000`, and from a minute
  later one line a minute that starts with `VERA20k relay interval_s=`.

If `status` shows that it failed or keeps restarting, the log says why. An error
about the relay signing key or about credentials means the key file is wrong or
missing: do step 4 again and run `sudo systemctl restart vera20k-relay`.

## 6. Go live

Tell the admin that the relay runs. Players' games test the relays in the
background, and the Relays view counts the networks that reached each one in the
last 30 minutes. Once players on two networks have reached it with its current
key, its row says `Players reach it: ready to go live.` and the admin presses
`Go live`. Until then it carries no match.

If no network reaches it while players are online, read its per-minute line
(`sudo journalctl -u vera20k-relay -n 3 --no-pager`):

- `received=0`: nothing reaches the server. Check the firewalls of step 1 and
  that the address on the dashboard is this server's.
- `authentication=` keeps rising: players reach it, but with tickets for a key it
  doesn't hold. Do step 4 again with the key the dashboard showed and restart the
  relay; if that key is lost, get [a new key](#a-new-key).
- `expired=` keeps rising: its clock is off. Check it as in step 1.

## Keeping it running

### Updating

When the official relays move to a new commit, the admin tells you which. A
restart ends every match on the relay, so:

1. The admin presses `Pause` on the Relays view. Matches in play there go on:
   wait until the relay's Matches count is 0.
2. Build the new commit in the folder of step 2:

   ```sh
   cd vera20k-relay
   rustup update stable
   git fetch origin
   git checkout --detach <new commit>
   cargo build --locked --release -p vera20k-relay --bin vera20k-relay
   ```

3. Keep the running file to go back to, install the new one and its service, and
   restart:

   ```sh
   sudo cp /usr/local/bin/vera20k-relay /usr/local/bin/vera20k-relay.previous
   sudo install -m 0755 -o root -g root target/release/vera20k-relay /usr/local/bin/vera20k-relay
   sudo install -m 0644 -o root -g root services/relay/vera20k-relay.service /etc/systemd/system/vera20k-relay.service
   sudo systemctl daemon-reload
   sudo systemctl restart vera20k-relay
   ```

4. Do the checks of step 5. Then the admin presses `Go live`.

To go back, install `/usr/local/bin/vera20k-relay.previous` the same way and
restart.

### System updates

Install the server's updates as usual: they don't restart the relay (step 3).
When one needs the relay restarted or the server rebooted, do it as in
[Updating](#updating): pause, wait until the Matches count is 0, restart or
reboot, check and go live. After a reboot the relay starts by itself.

### A new key

If the key may have leaked, or is lost: the admin pauses the relay, waits until
its Matches count is 0 and presses `New key`, which shows another key once.
Install it with step 4 and run `sudo systemctl restart vera20k-relay`. The relay
is back in testing until players reach it with the new key.

### Disk

The records of matches that were in play when the relay stopped end up in
`/var/lib/vera20k-relay/archive`, and nothing deletes them. Check the folder's
size now and then (`sudo du -sh /var/lib/vera20k-relay/archive`) and delete what
you no longer need.

### Stopping for good

The admin pauses the relay and, once its Matches count is 0, removes it on the
dashboard. Then:

```sh
sudo systemctl disable --now vera20k-relay
sudo rm /etc/vera20k/relay-ticket-key
```

## What the relay holds

The relay holds no accounts, passwords or game files. It sees the addresses of
the players who use it, which you should treat as private, and the commands of
the matches it carries, which it keeps on disk while a match lasts (and in
`archive`, above). Its log holds only per-minute counts.

Its key is its one secret: whoever has it can make tickets the relay accepts.
Keep it only in `/etc/vera20k/relay-ticket-key`, never in a chat, an AI tool, an
email, a screenshot, a command line or another file. If it may have leaked, get
[a new key](#a-new-key).
