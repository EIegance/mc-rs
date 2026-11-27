# Running your server on a Linux VPS

This guide takes you from "I have a Linux server" to "my friends join my world, and I manage it from the Server Manager on my Windows PC". It needs no other help. Every step has a command you can copy.

A **VPS** (virtual private server) is a computer you rent that runs all the time in a data centre. You control it by typing commands over the internet (this is called **SSH**). The **agent** (the file `mc-agent`) is a small program you put on the VPS once. It runs the Minecraft server, restarts it when it crashes, starts it when the VPS boots, makes backups, and lets the **Server Manager** on your PC control all of it over an encrypted connection.

You only type commands on the VPS for the first set-up and for a few repairs. Everything else (settings, files, worlds, backups, updates) is done with the mouse in the Server Manager.

<!-- TODO(coordinator): the guide says "the Server Manager" for mc-server-manager.exe; confirm the name the user sees in the Start menu / folder. -->

## 1. What you need

- **A VPS with an x86-64 CPU** (also called amd64 or "Intel / AMD"). ARM servers (for example Oracle's "Ampere" or AWS "Graviton") are **not supported**: the install stops with a message. If the provider's page says "ARM" or "aarch64", pick another plan.
- **Ubuntu 22.04, Ubuntu 24.04 or Debian 12** as the operating system, with **systemd** (all three have it). Choose one of these when you create the VPS.
- **Root access or a user with `sudo`.** Most providers give you the first one in the welcome email.
- **Memory and CPU.** A rough guide:

  | Players online at once | RAM | CPU cores |
  |---|---|---|
  | up to 5 | 2 GB | 1 |
  | 6 to 15 | 4 GB | 2 |
  | 16 to 30 | 8 GB | 4 |

  Disk: 20 GB is plenty for one server with a few worlds and a week of backups. A large render distance and many players cost more CPU. You can resize most plans later.
  <!-- TODO(coordinator): the RAM / CPU numbers are estimates, not measured. The code has no figures. Replace them with a measured idle and loaded RSS of mc_serve (and the Rust server's tick cost per player) before the user relies on them. -->
- **A Windows PC with the Server Manager** from the same build as the `mc-agent` file (they come in the same download).
- Two ports must be reachable from the internet: **25590 (TCP)** for the Server Manager and **25565 (TCP)** for the game. Voice chat also uses **25565 (UDP)**. Section 4 shows how to open them.

You do not need a domain name. The VPS's IP address (four numbers like `203.0.113.7`) is enough.

## 2. Connect to the VPS from Windows

Open **PowerShell** (Start menu, type `PowerShell`). Windows 10 and 11 already include `ssh` and `scp`.

1. Connect. Replace `root` with the user name your provider gave you, and the numbers with your VPS's IP address:

   ```
   ssh root@203.0.113.7
   ```

2. The first time, PowerShell asks:
   `The authenticity of host '203.0.113.7' can't be established ... Are you sure you want to continue connecting (yes/no)?`
   This is normal. It means "I have never talked to this computer before". Type `yes` and press Enter. (If you want to be strict, the provider's web console often shows the same fingerprint; compare them once.) Windows remembers it, and warns loudly if the server ever looks different later.
3. Log in with the **password** the provider gave you (nothing appears while you type it; that is normal), or with an **SSH key**.
   - A *password* is the quickest way to start.
   - An *SSH key* is a pair of files: a private one that stays on your PC and a public one you give to the provider when you create the VPS. It is safer than a password and has nothing to type. To make one, run `ssh-keygen` in PowerShell, press Enter at every question, and paste the contents of `C:\Users\<you>\.ssh\id_ed25519.pub` into the provider's "SSH keys" box when you create the VPS. After that `ssh root@203.0.113.7` logs in without a password.
4. When you see a prompt like `root@myvps:~#`, you are on the VPS. Type `exit` to leave it.

If you log in as a normal user instead of `root`, put `sudo` in front of the commands in this guide (the guide already does).

**Optional but wise:** update the VPS once before you start, then reboot:

```
sudo apt update && sudo apt upgrade -y
sudo reboot
```

The connection drops. Wait a minute and connect again.

## 3. Copy the agent to the VPS and install it

### 3.1 Find the file

On your PC, the agent is one file:

- in the folder this guide came in (`linux-server-<version>`), the file is called `mc-agent-<version>` (for example `mc-agent-0.7.24`);
- in the installed game folder, it is `linux\mc-agent`.

The version number in the name does not matter. It is the same file.

### 3.2 Copy it

In PowerShell **on your PC** (not on the VPS), go to the folder that has the file and copy it. Replace `mc-agent-0.7.24` with your file's name:

```
cd "C:\path\to\the\folder\with the file"
scp .\mc-agent-0.7.24 root@203.0.113.7:mc-agent
```

The part after the last colon (`mc-agent`) is the name the file gets on the VPS. Keep it. Type the password if it asks. When it ends it prints the file size, usually several tens of MB.

The Server Manager has the same instructions: **Add Linux host...** then **How to install**. It also has a **Copy the install command** button for step 3.3.

### 3.3 Install

Connect to the VPS again (`ssh root@203.0.113.7`) and run:

```
chmod +x mc-agent && sudo ./mc-agent install
```

`chmod +x` marks the file as a program. `install` does the following, and prints a line for each:

- creates a system user called `mc-agent` (a user nobody can log in as, which is what the server runs as);
- copies the agent to `/var/lib/mc-agent/bin/` and unpacks the server program it carries;
- creates a first server called `default`;
- creates a systemd service (`mc-agent`) and starts it. It also starts by itself every time the VPS boots;
- if the firewall `ufw` is on, opens the ports (see section 4).

Then it prints a summary like this:

```
mc-agent 0.7.24 is installed (0.7.24-1a2b3c4d).
  Pair code:   K7QF-2MXD   (valid 30 minutes, one use; `sudo mc-agent pair` makes a new one)
  Address:     203.0.113.7 10.0.0.5  port 25590
  Fingerprint: ab12-cd34-ef56-7890
  Servers:     game port 25565
```

**Keep this window open** or copy these four lines somewhere. You need:

- the **pair code** (valid 30 minutes; you can make a new one any time);
- the **address**: the one that is your VPS's *public* IP. If the list has several, the public one is the one your provider shows on its web page (an address starting with `10.`, `172.16.` to `172.31.` or `192.168.` is private and does not work from home);
- the **fingerprint**: a short code that identifies this particular agent. You will compare it in section 5.

If it ends with an error instead, see the table in section 9.

<!-- TODO(coordinator): `mc-agent` is NOT on the PATH after install (the file sits in /var/lib/mc-agent/bin/). The Manager's texts and this guide say `sudo mc-agent pair` / `status`. Either make install create the symlink /usr/local/bin/mc-agent (preferred), or keep step 3.4. -->

### 3.4 Make the short command work

The install puts the program in `/var/lib/mc-agent/bin/`, which is not in the list of places the shell looks. Run this once so that `mc-agent` works as a command later:

```
sudo ln -sf /var/lib/mc-agent/bin/mc-agent /usr/local/bin/mc-agent
```

Check that it works, and that the service is running:

```
sudo mc-agent status
systemctl status mc-agent
```

`status` lists the service state, the agent's version, the fingerprint, the servers and the paired PCs. `systemctl status` should say `active (running)` in green. Press `q` to leave it. You can now delete the copy you uploaded (`rm ~/mc-agent`).

## 4. Open the firewall

Two firewalls can block you. Both must be open.

**4.1 The firewall on the VPS (`ufw`).** Check it:

```
sudo ufw status
```

- `Status: inactive`: there is no firewall on the VPS. Nothing to do here.
- `Status: active`: the installer already ran `ufw allow 25590/tcp` and `ufw allow 25565/tcp` and printed `ufw: opened ...`. For **voice chat** also allow the UDP port (the installer does not open UDP):

  ```
  sudo ufw allow 25565/udp
  ```

  Voice still works without it, but only through the slower game connection.
  <!-- TODO(coordinator): confirm against the code that voice uses UDP on voice-port (0 = the game port, so 25565) and falls back to the game TCP connection (crates/mc-server/src/voice_net.rs, mc_serve.rs line ~383; a NEW server gets voice-enabled=true). The installer opens TCP only; maybe it should open the UDP port too. -->

  Never turn on `ufw` before allowing SSH, or you lock yourself out. If you want to turn it on: `sudo ufw allow OpenSSH` first, then `sudo ufw enable`, then run `sudo ./mc-agent install` again to open the agent's ports (it is safe to run twice).

**4.2 The provider's own firewall.** Most providers have a second firewall that sits in front of the VPS, in their web page. It is called a *cloud firewall*, *security group* or *network rules*, depending on the provider. **A VPS created with the default rules usually has only SSH (port 22) open**, so the agent cannot be reached until you add:

| Protocol | Port | What for |
|---|---|---|
| TCP | 22 | SSH (already open; do not close it) |
| TCP | 25590 | the Server Manager (the agent) |
| TCP | 25565 | the game |
| UDP | 25565 | voice chat |

Allow them from "any" / `0.0.0.0/0`. (If you only ever connect from home, you can restrict 25590 to your home's IP address, but then it stops working when your IP changes.) Some images also come with their own `iptables` rules; if everything else is right and the ports are still closed, ask the provider's support or look at `sudo iptables -L -n`.

You can test the agent's port from your PC in PowerShell:

```
Test-NetConnection 203.0.113.7 -Port 25590
```

`TcpTestSucceeded : True` means the door is open.

## 5. Pair the Server Manager

**Pairing** teaches the VPS that your PC is allowed to control it, once. Afterwards the PC remembers the VPS and reconnects by itself.

1. Open the Server Manager on your PC.
2. In the left column press **Add Linux host...**
3. Fill in:
   - **Address:** the VPS's public IP address;
   - **Port:** leave `25590`;
   - **Pair code:** the code from the install (`K7QF-2MXD`; upper or lower case, with or without the dash);
   - **Name:** anything you like (for example `vps1`). It is shown in the list.
4. Press **Pair**. After a few seconds the message line says `Paired with vps1 (key ab12-cd34-ef56-7890). Connecting...`.
5. **Check the fingerprint.** The key in that message must be the same as the **Fingerprint** the install printed (or `sudo mc-agent status` prints). You can look at it again later: click the host's name in the left list, and read the **Agent key** row. If they are the same, you are talking to your own VPS. If they differ, see "wrong fingerprint" in section 9.

The pair code is the secret that makes pairing safe:

- it works **once** and only for **30 minutes**;
- after **10 wrong attempts** it stops working altogether;
- without an active code the agent refuses every pairing attempt.

If you are too slow or fail, run `sudo mc-agent pair` on the VPS to get a new code.

<!-- TODO(coordinator): the PLAN checklist says "the fingerprint matches" at pairing, but the dialog only shows the fingerprint AFTER pairing (status line, Host page). Confirm this is what we want, or show the fingerprint in the dialog before the user can press Pair (it cannot: the key is learned by the handshake with the code). -->

After pairing, the host appears in the left list with a green dot, and its server `default` below it.

## 6. Your first server

1. Click **default** (under your host's name).
2. The first install already unpacked the server program that the `mc-agent` file carries, so you do **not** need to push a build. (Check: click the host's name in the left list; the **Server build** section says `Installed`.)
3. Click **Start**. The **Console** tab shows the server starting. It is ready when it says `Done` and `Listening on`.
4. Join from the game: **Multiplayer**, **Add Server**, address `203.0.113.7` (or `203.0.113.7:25565`), then join. If your game is an older build than the server, the game offers you the update in-game.
5. In the Console tab you can type any server command in the line at the bottom (for example `op yourname`, `say hello`, `list`). **Stop** saves the world and shuts the server down cleanly; **Restart** does Stop and Start.
6. To change **settings** (the message of the day, difficulty, max players, the extension switches), use the **Properties** and **Extensions** tabs. Press save, then **Restart** for the change to apply. This works exactly as for a server on your own PC.

The game port is in the install summary (`Servers: game port 25565`). To use another one, change `server-port` on the **Properties** tab, restart, and open that port in both firewalls (section 4).

## 7. Everyday use

### Files

The **Files** tab shows the server's folder on the VPS. You can browse, upload files and folders from your PC, download a file, download a folder as a zip, open a text file (such as `ops.txt` or `server.properties`) in the built-in editor and save it, rename, copy, move and delete. Interrupted uploads resume when the connection comes back. The agent refuses a transfer that would leave less than 1 GB of free disk.

### Worlds

The **Worlds** tab lists the worlds on the VPS with their sizes. From it you can make a backup now, duplicate a world, delete a world (not while the server runs) and use a world from the next start (**Use it from the next start**: this sets `level-name`).

### Backups and restore

By default the agent backs up the current world **every day at 04:00** (the VPS's own clock, usually UTC), keeps the **newest 7**, and **skips a backup when nobody has played** since the last one. Change this on the host page (click the host's name): section **Backups and supervision**, with the fields *Every*, *from*, *keep* and the *Skip a backup when nobody played* box. **Back up now** is on the Worlds tab. The backups are zip files in `/var/lib/mc-agent/backups/<server>/`, one per backup, named `<world>-<date-time>.zip`. The Worlds tab lists them (with **Download...** and **Delete...** buttons), and you can download them to your PC. A backup keeps the world safe from corruption and mistakes, but it lives on the same disk as the world: **download one now and then** (a VPS that dies takes its backups with it).

To **restore**: stop the server, open the **Worlds** tab, find the backup in the list, press **Restore** on it and confirm what the Manager asks. Start the server again.
<!-- TODO(coordinator): the Restore button on the Worlds tab is RM-8 work in progress (today the page says "Restore is not offered"). Confirm the final behaviour (does it ask first, does it keep the old world, does it need the server stopped) and rewrite this paragraph from the real UI. Until it lands the manual way is: stop the server, Files tab, delete or rename the world folder, upload the backup zip and unpack it in the server's folder (zip entries are `<world>/...`). -->

### Updates, and rolling back

A new build of the game and server comes with each new download. To put it on the VPS:

1. Install the new build on your PC (the Server Manager comes with it) and restart the Manager.
2. Click the host's name. In the **Server build** section the Manager says `Ready to push: version ...`.
3. Choose **Restart the servers now** (the servers save, the new build is swapped in, and they start again; if one does not come up, everything goes back to the old build by itself) or **At the next server start**. Press **Push build**.
4. **Also send the client update** (a tick box) makes the VPS offer the newer game to players who join with an older one.
5. If the new build misbehaves, press **Roll back...** and confirm. It goes back to the build before it. The VPS keeps the three newest builds.

The same button updates the **agent** itself: when the build carries a newer `mc-agent`, the agent replaces itself and restarts by itself within seconds (the Manager reconnects, servers that were running start again). If the Manager says *"This agent is too old for updates from here"*, copy the new file to the VPS as in section 3.2 and run `sudo ./mc-agent install` again once. It keeps your servers, worlds, keys and pairings. (It restarts the agent, so a running server stops and starts again; it also prints a new pair code, which you can ignore.)

### Auto-restart and start at boot

On the host page, **Backups and supervision**, two boxes are on by default:

- **Restart after a crash:** if the server stops by itself, the agent starts it again after 5 seconds, then 10, 20, 40... up to 5 minutes between tries. After 5 crashes within 15 minutes it gives up, shows `crashed` in the list, and waits for you to press **Start** (look at the Console tab first: something is wrong).
- **Start when the machine boots:** after a VPS reboot, a server that was running comes back by itself. **A server you stopped with Stop stays stopped** after a reboot.

You can close the Server Manager and turn your PC off. The server, the backups and the restarts all go on. The Manager reconnects when you open it again.

## 8. Moving to a new VPS, and other changes

- **Moving to a new VPS.** Set up the new VPS as in sections 1 to 5 (it becomes a second host in the Manager; it has its own fingerprint). On the old host, **Files** tab: download the server folder as a zip (or at least the world folder and `server.properties`). On the new host, upload it into its server folder and restart. Check that the world loads, tell your players the new address, then delete the old host: click its name, **Unpair this PC...**, and cancel the old VPS at the provider.
- **A new PC, or an additional PC.** Run `sudo mc-agent pair` on the VPS, then **Add Linux host...** on the new PC with the new code. Every paired PC has full control.
- **A PC is lost or stolen.** On the VPS run `sudo mc-agent status` (it lists the paired PCs) and then `sudo mc-agent unpair "NAME"` for that PC, or `sudo mc-agent unpair --all` for all of them (then pair the PCs you still have again). Its open connection closes within 2 seconds. From a working PC you can also click the host's name and **Remove** the lost PC in **Paired PCs**.
- **Unpair this PC** (host page, button **Unpair this PC...**) makes the VPS forget this PC. The servers keep running. To use the host again you pair again with a new code.
- **Uninstall.** `sudo mc-agent uninstall` stops and removes the service and the program; your servers, worlds, backups and keys stay in `/var/lib/mc-agent`. `sudo mc-agent uninstall --purge` also deletes all of that, after asking you to type the VPS's host name. Download what you want to keep first. If you made the shortcut in step 3.4, also run `sudo rm /usr/local/bin/mc-agent`.

## 9. Troubleshooting

| What you see | Likely cause | What to check or do |
|---|---|---|
| `install` says "must be run as root" | You forgot `sudo` | `sudo ./mc-agent install` |
| `install` says "x86-64 Linux only" | ARM VPS, or not Linux | `uname -m` must print `x86_64`. Make a new VPS with an Intel / AMD plan |
| `install` says "systemd was not found" | A very minimal image or a container | Use Ubuntu 22.04 / 24.04 or Debian 12 on a normal VPS plan. Containers (OpenVZ, LXC without systemd) are not supported |
| `sudo: command not found` | Some Debian images have no sudo | `su -` (the root password), then run the same commands without `sudo`, in the folder that holds the file |
| `Permission denied` from `mc-agent status` or `pair` | Missing `sudo` | The agent's files belong to the `mc-agent` user. Put `sudo` in front |
| `sudo: mc-agent: command not found` | The shortcut of step 3.4 is missing | Run step 3.4, or use the full path: `sudo /var/lib/mc-agent/bin/mc-agent status` |
| "Cannot reach ... (timed out)" when pairing, or the host stays on "Reconnecting" | The port is not open. This is the most common problem | 1) Is the agent running? On the VPS: `systemctl status mc-agent`. 2) Right IP? It must be the public one. 3) Provider's cloud firewall allows TCP 25590 (section 4.2)? 4) `sudo ufw status` shows 25590 (4.1)? 5) From your PC: `Test-NetConnection IP -Port 25590`. 6) Does it work from your phone's hotspot? Some office / school networks block unusual ports |
| "Cannot find ...: ..." | The address is mistyped or the name does not exist | Use the IP address, not a name |
| "Cannot reach ... (connection refused)" | Nothing listens on that port: the agent is stopped, or uses another port | `systemctl status mc-agent`; `sudo mc-agent status` shows the port. `sudo systemctl restart mc-agent` |
| "The host refused: the code is wrong, expired ..." | Typo, code older than 30 minutes, already used, or burnt after 10 wrong tries | `sudo mc-agent pair` prints a new code. Type it exactly (the letters O, I and L are not used: the Manager reads them as 0, 1 and 1) |
| Fingerprint is not the one the install printed | You paired with another machine than you think (wrong IP, or someone else's VPS), or the agent was reinstalled with `--purge` and made a new key | Press **Unpair this PC...** on the host page, check the address, run `sudo mc-agent status` on the machine you mean, and pair again. If you do not know why it changed, do not use that host. See "Security" below |
| "This PC is not (or no longer) paired with the host, or the host's key changed" | Someone ran `unpair` on the VPS, or the VPS was reinstalled with `--purge` | Click the host's name, **Unpair this PC...**, then **Add Linux host...** with a new code from `sudo mc-agent pair` |
| "The agent is too old for this Server Manager: update the agent" | The Manager is newer than the agent on the VPS | Copy the `mc-agent` file of the new download to the VPS (section 3.2) and run `sudo ./mc-agent install` again |
| "The agent needs a newer Server Manager" | The reverse | Install the newer download on your PC |
| The server will not start, or shows `crashed` | Many causes | Read the **Console** tab first. On the VPS: `sudo tail -n 100 /var/lib/mc-agent/servers/default/server.log` (the game's own log) and `journalctl -u mc-agent -e` (the agent's log; `-e` jumps to the end). Common: the port is used by another program (`sudo ss -ltnp \| grep 25565`), out of memory (`free -h`), full disk (below), a world that was changed by hand |
| "this file carries no server build" at install | The file is not the `mc-agent` of the download | Copy the right file (section 3.1) |
| Players cannot join, but the Manager works | Game port 25565 is closed | Open TCP 25565 in both firewalls (section 4); check the Manager's console says `Listening on` |
| Voice chat does not work | UDP is blocked | Open UDP 25565 in both firewalls. Voice then uses UDP; without it, the slow fallback |
| "no_space" in the Manager, uploads refused, or the server stops saving | The disk is full | `df -h` shows the usage. `sudo du -sh /var/lib/mc-agent/* ` shows the big folders. Delete old backups on the **Worlds** tab (or lower *keep* on the host page), delete unused worlds, and trim the logs: `sudo journalctl --vacuum-size=100M`. The agent keeps 1 GB free for itself |
| The host page says "update the agent" or the update does not take | The agent has no update key or is too old | Run `sudo ./mc-agent install` with the new file once (section 7, Updates) |
| I forgot my pair code, or it ran out | Codes last 30 minutes | `sudo mc-agent pair` |
| The VPS was reinstalled by the provider, or I lost access | The old key is gone | Install again (sections 3 to 5). The Manager's old entry for it must be removed first: **Unpair this PC...** |

**Logs in short:** the **Console** tab (the server's live output; kept up to 20 000 lines while the agent runs), `/var/lib/mc-agent/servers/<name>/server.log` (the server's file log), `journalctl -u mc-agent -e` (the agent itself). <!-- TODO(coordinator): confirm server.log is written by mc_serve in the agent's server folder by default (server-log-times defaults on; serverlog::install writes files.join("server.log")); the agent does not forward the server's output to journalctl. -->

## 10. Security

**What pairing protects.** The pair code is used once to set up a private encrypted channel between your PC and the VPS; the VPS then remembers your PC's key and accepts only paired PCs. Nobody who can see your network traffic can read it or change it, and nobody can join without a code you made. Pairing is *full control*: a paired PC can start and stop the server, read and change every file in the agent's folder, and push a program that runs on the VPS (as the `mc-agent` user). So pair only PCs you trust, and remove a PC you no longer use (section 8).

**Keep the pair code secret.** Treat it like a password, even though it lasts only 30 minutes: do not post it in chat, and do not leave a window with it open on a shared screen. If you think someone saw it, run `sudo mc-agent pair` (which replaces the old code) and pair at once. The agent **never runs as root**: it runs as its own user `mc-agent` with no login, with a locked-down service (no new privileges, read-only system, no access to anyone's home folder), so a bug in the server cannot take over the VPS. Only `install` and `uninstall` need `sudo`. Keep the VPS itself up to date (`sudo apt update && sudo apt upgrade`) and use an SSH key instead of a password if you can.
