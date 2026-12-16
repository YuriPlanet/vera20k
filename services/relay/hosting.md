# Hosting a relay

A relay carries the game traffic of online matches. The lobby gives each match a
relay near its players, so a relay in a new region gives the players there a
better connection. This guide sets up a relay that a lobby admin has added on the
admin dashboard's Relays view, on a Linux server, and keeps it running.

A person or an AI agent can follow it as written: do the steps in order, and go on
only when a step's check passes. How the relay works is in the
[README](README.md).

## For AI agents

- Run only the commands written here, in order, each code block as a whole in one
  shell. When a check fails or a command errors, stop and tell the person what
  you saw.
- Change no firewall rule other than opening UDP port 5000, and leave SSH and
  other services alone.
- Never ask for, read, print, copy or store the relay key, and never open
  `/etc/vera20k/relay-ticket-key`. Step 4 is the person's: hand it over and wait
  until they say it is done. If the key appears in the conversation anyway, tell
  them it needs replacing ([A new key](#a-new-key)).

## What you need

- **A Linux server with systemd, a public IPv4 address and SSH open only to your
  own address.** The commands here are for Ubuntu 24.04 LTS on x86-64.
  - One CPU core and 1 GB of memory are plenty: the relay's service is capped at
    384 MB.
  - A few GB of free disk are enough for normal use, as a match's records take a
    few MB per hour of play. A relay full to its limit could use about 22 GB.
    Building on the server takes a few GB more.
- **From the admin who added the relay:**
  - the **address** they entered: this server's public IPv4 address, or a
    hostname that points to it, with port 5000, such as `203.0.113.10:5000`;
  - the **commit** to build, the one the official relays run;
  - the **setup brief** from the Relays page. You can give it to the person
    preparing the server or their AI agent. It has no key.

The relay needs just one private key. Wait until step 4 to generate it.
The server never needs the lobby's admin key or credentials for other relays.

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

Open UDP port 5000 to everyone:

- In your cloud provider's firewall, allow UDP port 5000 in from anywhere.
- If the server's own firewall, ufw, is active (`sudo ufw status` shows
  `Status: active`), run `sudo ufw allow 5000/udp`.
- If ufw is inactive but `sudo iptables -S INPUT` still lists a `REJECT` or
  `DROP` rule, which some providers' images add, allow the port before it and
  keep that over reboots:

  ```sh
  sudo iptables -I INPUT -p udp --dport 5000 -j ACCEPT
  sudo netfilter-persistent save
  ```

## 2. Build the relay

Install the tools and fetch the source at the commit the admin gave you:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config git curl ca-certificates
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
git clone --filter=blob:none --single-branch --no-checkout https://github.com/YuriPlanet/vera20k.git ~/vera20k-relay
git -C ~/vera20k-relay checkout --detach <commit>
```

Then build it:

```sh
cd ~/vera20k-relay
. "$HOME/.cargo/env"
cargo build --locked --release -p vera20k-relay --bin vera20k-relay
```

Check: `git -C ~/vera20k-relay rev-parse HEAD` starts with the commit the admin
gave you, and `ls -l ~/vera20k-relay/target/release/vera20k-relay` shows the file.

The source takes about 650 MB of disk. The build takes some minutes and more
memory than the relay itself. If it stops because the server ran out of memory
(the error says `SIGKILL` or `Killed signal terminated program`), add 4 GB of
swap and run the build block again:

```sh
sudo fallocate -l 4G /swapfile
sudo chmod 600 /swapfile
sudo mkswap /swapfile
sudo swapon /swapfile
```

The swap lasts until the next reboot. To free its disk once the build is done:
`sudo swapoff /swapfile && sudo rm /swapfile`.

You can also build on another Ubuntu 24.04 x86-64 computer, with the same two
blocks, and copy the result to the same paths on the server:

```sh
ssh <server> mkdir -p vera20k-relay/target/release vera20k-relay/services/relay
scp ~/vera20k-relay/target/release/vera20k-relay <server>:vera20k-relay/target/release/
scp ~/vera20k-relay/services/relay/vera20k-relay.service <server>:vera20k-relay/services/relay/
```

## 3. Install it

```sh
cd ~/vera20k-relay
id vera20k-relay >/dev/null 2>&1 || sudo useradd --system --no-create-home --shell /usr/sbin/nologin vera20k-relay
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

A person does this step in a terminal on the server. An AI agent must stop
here and wait for confirmation before continuing.

When the terminal is ready, the admin chooses **Generate key** on the
relay's row. The dashboard shows it once. If someone else operates the
server, pass it directly to that person using a private, disappearing
message and delete the message on both sides after installation. Keep
the key out of the setup brief. If a key has already been issued, use
that one. **New key** invalidates the previous key immediately.

The command asks for the key without showing it, checks that it is 64
hexadecimal digits and writes it to a file only root can read. If sudo first asks
for your account's password, type that at its prompt. Then paste the key at the
`Relay key:` prompt and press Enter:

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

Then check that it can be reached. From another computer, send it a test packet,
with the relay's address in place of `203.0.113.10`:

```sh
echo test | nc -u -w1 203.0.113.10 5000
```

Check: within a minute, a line of `sudo journalctl -u vera20k-relay -n 3 --no-pager`
shows `received=` above 0. The relay counts the test packet as `malformed` and
ignores it. If `received=0`, the firewalls of step 1 stop it.

## 6. Go live

Tell the admin the relay is running. Once the browser gateway lists the
address, the admin can press **Test connection**. A successful reply
confirms the relay answers the game's handshake with the expected key.
The test does not start a match or count as a player network.

The **Player checks** column counts successful reports from distinct
networks in the last 30 minutes. After a key or address change the lobby
waits two minutes for earlier tickets to expire. Wait for fresh reports
from two networks and **Ready to go live**, then press **Go live**.
The relay takes no matches while in testing.

If no network reaches it while players are online, read its last few lines
(`sudo journalctl -u vera20k-relay -n 3 --no-pager`). Each line counts only its
own minute:

- `received=0`: nothing reaches the server. Check the firewalls of step 1 and
  that the address on the dashboard is this server's.
- `authentication=` above 0, minute after minute: players reach it, but with
  tickets for a key it doesn't hold. Do step 4 again with the key the dashboard
  showed and restart the relay. If that key is lost, get
  [a new key](#a-new-key).
- `expired=` above 0, minute after minute: its clock is off. Check it as in
  step 1.

## Keeping it running

### Updating

When the official relays move to a new commit, the admin tells you which. A
restart ends every match on the relay, so:

1. The admin presses `Pause` on the Relays view. Matches in play there go on:
   wait until the relay's Matches count is 0.
2. Fetch the new commit and build it:

   ```sh
   cd ~/vera20k-relay
   . "$HOME/.cargo/env"
   rustup update stable
   git fetch origin
   git checkout --detach <new commit>
   cargo build --locked --release -p vera20k-relay --bin vera20k-relay
   ```

   If you build on another computer, do this there and copy the result as in
   step 2.
3. Keep the running file to go back to, install the new one and its service, and
   restart:

   ```sh
   cd ~/vera20k-relay
   sudo cp /usr/local/bin/vera20k-relay /usr/local/bin/vera20k-relay.previous
   sudo install -m 0755 -o root -g root target/release/vera20k-relay /usr/local/bin/vera20k-relay
   sudo install -m 0644 -o root -g root services/relay/vera20k-relay.service /etc/systemd/system/vera20k-relay.service
   sudo systemctl daemon-reload
   sudo systemctl restart vera20k-relay
   ```

4. Do the checks of step 5. Then the admin presses `Go live`.

To go back to the file you kept, with the relay paused and no match on it:

```sh
sudo install -m 0755 -o root -g root /usr/local/bin/vera20k-relay.previous /usr/local/bin/vera20k-relay
sudo systemctl restart vera20k-relay
```

### System updates

Install the server's updates as usual: they don't restart the relay (step 3).
When one needs the relay restarted or the server rebooted, do it as in
[Updating](#updating): pause, wait until the Matches count is 0, restart or
reboot, check and go live. After a reboot the relay starts by itself.

### A new key

If the key is lost or may have leaked, pause a live relay and wait for its
Matches count to reach 0. For a relay already in testing, skip the pause.
Choose **More actions** then **New key**. The dashboard shows the new key
once and puts the relay back in testing. Install it with step 4 and run
`sudo systemctl restart vera20k-relay`. Once players reach it with the new key,
the admin presses `Go live` (step 6).

### Disk

The records of matches that were in play when the relay stopped stay in
`/var/lib/vera20k-relay`, and a later start moves the old ones into its
`archive` folder. Nothing deletes them. Check the folder's size now and then
(`sudo du -sh /var/lib/vera20k-relay`) and delete from `archive` what you no
longer need.

### Stopping for good

The admin pauses the relay and, once its Matches count is 0, removes it on the
dashboard. Then:

```sh
sudo systemctl disable --now vera20k-relay
sudo rm /etc/vera20k/relay-ticket-key
sudo rm -r /var/lib/vera20k-relay
```

## What the relay holds

The relay holds no accounts, passwords or game files. It sees the addresses of
the players who use it, which you should treat as private, and the commands of
the matches it carries, which it keeps on disk ([Disk](#disk)). Its log holds
only per-minute counts.

Its key is its one secret: whoever has it can make tickets the relay accepts.
Apart from the one handover from the admin, keep it only in
`/etc/vera20k/relay-ticket-key`: never in a chat, an AI tool, an email, a
screenshot, a command line or another file. If it may have leaked, get
[a new key](#a-new-key).
