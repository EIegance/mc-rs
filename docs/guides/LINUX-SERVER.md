# Running your server on a Linux machine

This guide takes you from "I have a Linux machine" to "my friends join my world, and I manage the server from the Server Manager on my Windows PC". It needs no other help. Every step has a command you can copy.

It covers two set-ups:

- **A Linux PC at home** (an old desktop or laptop, a mini PC), on the same network as your Windows PC. This is the main case, and sections 1 to 8 are written for it. The Server Manager reaches the Linux PC **only over your home network**, never over the internet.
- **A rented VPS** (a computer in a data centre) that you manage from anywhere. This needs a few extra steps, described in the shorter section 9.

The **agent** (the file `mc-agent`) is a small program you put on the Linux machine once. It runs the Minecraft server, restarts it when it crashes, starts it when the machine boots, makes backups, and lets the **Server Manager** on your Windows PC control all of it over an encrypted connection. The Linux machine does not need a screen, a keyboard or a desktop once it is set up.

You only type commands on the Linux machine for the first set-up and for a few repairs. Everything else (settings, files, worlds, backups, updates) is done with the mouse in the Server Manager.

<!-- TODO(coordinator): the guide says "the Server Manager" for mc-server-manager.exe; confirm the name the user sees in the Start menu / folder. -->
<!-- TODO(coordinator): THE LAN-ONLY AGENT IS A PARALLEL SLICE (user 2026-11-27). This guide describes it as the coordinator wrote it: the agent accepts the Manager only from private addresses (10/8, 172.16/12, 192.168/16, link-local, IPv6 ULA / fe80), the installer's ufw rule opens 25590 only to those ranges, `sudo mc-agent install --allow-internet` (and a Host-tab switch) opens it to everyone. After it lands, check every sentence that says so (sections 3.3, 4, 9, 11) against the real flag name, the installer's printed lines, the Host-tab switch's label and the refusal message the Manager shows. -->

## 1. What you need

- **A Linux machine with an x86-64 CPU** (also called amd64, "Intel / AMD": every ordinary PC and laptop). ARM machines (a Raspberry Pi, Oracle's "Ampere" servers, AWS "Graviton") are **not supported**: the install stops with a message.
- **Ubuntu 22.04, Ubuntu 24.04 or Debian 12** with **systemd** (all three have it). Server or desktop edition both work; the server edition needs no screen.
- **A user with `sudo`** (the user you made when you installed Linux does).
- **A wired network cable** to the router if you can. Wi-Fi works, but a wired machine drops fewer players.
- **Memory and CPU.** A rough guide:

  | Players online at once | RAM | CPU cores |
  |---|---|---|
  | up to 5 | 2 GB | 1 |
  | 6 to 15 | 4 GB | 2 |
  | 16 to 30 | 8 GB | 4 |

  Disk: 20 GB is plenty for one server with a few worlds and a week of backups. A large render distance and many players cost more CPU.
  <!-- TODO(coordinator): the RAM / CPU numbers are estimates, not measured. The code has no figures. Replace them with a measured idle and loaded RSS of mc_serve (and the Rust server's tick cost per player) before the user relies on them. -->
- **Your Windows PC with the Server Manager**, from the same build as the `mc-agent` file (they come in the same download), **on the same home network** (the same router, by cable or Wi-Fi).
- **Your router's settings page**, so friends can join from outside (section 4.2). If only people in your house play, you do not need this.

Two ports matter: **25590 (TCP)** is the Server Manager's door into the agent. It is for your home network only. **25565** is the game's port (TCP, and UDP for voice chat). Only the game port is ever shown to the internet.

## 2. Connect to the Linux machine from Windows

You can type the commands on the Linux machine itself, if it has a screen and keyboard: open the program called **Terminal**. Doing it from your Windows PC is more comfortable, because you can copy and paste. That uses **SSH**: typing commands on another computer over the network.

1. **Find the Linux machine's address** on your network (an *IP address*, four numbers like `192.168.1.50`). On the Linux machine, in the Terminal, run:

   ```
   hostname -I
   ```

   The first number group printed is its address (it starts with `192.168.`, `10.` or `172.16.` to `172.31.`). Write it down.
2. **Make sure the SSH server is there.** Ubuntu *Server* has it. Ubuntu or Debian *Desktop* often does not. On the Linux machine run:

   ```
   sudo apt update && sudo apt install -y openssh-server
   ```

3. **Give it a fixed address**, so it is always found at the same number. The easiest way is in your router's settings (usually called "DHCP reservation", "static lease" or "address reservation": pick the Linux machine from the list of devices and reserve its current address). Without it, the router may give the machine a new number after a restart, and the Manager no longer finds it (section 10 says what to do then).
4. **Connect.** Open **PowerShell** on your Windows PC (Start menu, type `PowerShell`). Windows 10 and 11 already include `ssh` and `scp`. Replace `me` with your Linux user name and the numbers with the machine's address:

   ```
   ssh me@192.168.1.50
   ```

5. The first time, PowerShell asks:
   `The authenticity of host '192.168.1.50' can't be established ... Are you sure you want to continue connecting (yes/no)?`
   This is normal. It means "I have never talked to this computer before". Type `yes` and press Enter. Windows remembers it.
6. Log in with your Linux **password** (nothing appears while you type it; that is normal). (At home a password is fine; section 9 shows SSH keys, the safer way for a VPS.)
7. When you see a prompt like `me@mybox:~$`, you are on the Linux machine. Type `exit` to leave it.

**Optional but wise:** update the machine once before you start, then reboot:

```
sudo apt update && sudo apt upgrade -y
sudo reboot
```

The connection drops. Wait a minute and connect again.

## 3. Copy the agent to the Linux machine and install it

### 3.1 Find the file

On your Windows PC, the agent is one file:

- in the folder this guide came in (`linux-server-<version>`), the file is called `mc-agent-<version>` (for example `mc-agent-0.7.24`);
- in the installed game folder, it is `linux\mc-agent`.

The version number in the name does not matter. It is the same file.

### 3.2 Copy it

In PowerShell **on your Windows PC** (not on the Linux machine), go to the folder that has the file and copy it. Replace `mc-agent-0.7.24` with your file's name, and `me@192.168.1.50` with your user and address:

```
cd "C:\path\to\the\folder\with the file"
scp .\mc-agent-0.7.24 me@192.168.1.50:mc-agent
```

The part after the last colon (`mc-agent`) is the name the file gets on the Linux machine (in your home folder). Keep it. Type the password if it asks. When it ends it prints the file size, usually several tens of MB.

The Server Manager has the same instructions: **Add Linux host...** then **How to install**. It also has a **Copy the install command** button for step 3.3, and an **Open the full guide** button that opens this guide.

### 3.3 Install

Connect to the Linux machine again (`ssh me@192.168.1.50`) and run:

```
chmod +x mc-agent && sudo ./mc-agent install
```

`chmod +x` marks the file as a program. `install` does the following, and prints a line for each:

- creates a system user called `mc-agent` (a user nobody can log in as, which is what the server runs as);
- copies the agent to `/var/lib/mc-agent/bin/` and unpacks the server program it carries;
- creates a first server called `default`;
- creates a systemd service (`mc-agent`) and starts it. It also starts by itself every time the machine boots;
- if the firewall `ufw` is on, opens the ports (see section 4).

By default the agent talks to the Server Manager **only when it comes from your home network** (an address that starts with `192.168.`, `10.`, `172.16.` to `172.31.`, or another private kind). A connection from the internet is refused before anything else happens. (Section 9 shows how to switch this off for a VPS.)

Then it prints a summary like this:

```
mc-agent 0.7.24 is installed (0.7.24-1a2b3c4d).
  Pair code:   K7QF-2MXD   (valid 30 minutes, one use; `sudo mc-agent pair` makes a new one)
  Address:     192.168.1.50  port 25590
  Fingerprint: ab12-cd34-ef56-7890
  Servers:     game port 25565
```

**Keep this window open** or copy these four lines somewhere. You need:

- the **pair code** (valid 30 minutes; you can make a new one any time);
- the **address** (this is the home-network address from step 2);
- the **fingerprint**: a short code that identifies this particular agent. You will compare it in section 5.

If it ends with an error instead, see the table in section 11.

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

## 4. Open the ports

Three things can block a connection: the firewall on the Linux machine, your router, and (for a VPS only) the provider's firewall. At home, two of them matter.

**The rule in one line: the Manager's port 25590 is used inside your home only. The router forwards the game port 25565 and nothing else. Never forward 25590.**

### 4.1 The firewall on the Linux machine (`ufw`)

Check it:

```
sudo ufw status
```

- `Status: inactive`: there is no firewall on the machine. Nothing to do here (the router still protects you, as long as you forward only 25565).
- `Status: active`: the installer already ran `ufw` rules for you and printed lines starting with `ufw:`. It opens the game port **25565 (TCP)** to everyone, and the agent's port **25590 (TCP)** only to the home-network addresses. For **voice chat** also allow the UDP port (the installer does not open UDP):

  ```
  sudo ufw allow 25565/udp
  ```

  Voice still works without it, but only through the slower game connection.
  <!-- TODO(coordinator): confirm against the code that voice uses UDP on voice-port (0 = the game port, so 25565) and falls back to the game TCP connection (crates/mc-server/src/voice_net.rs, mc_serve.rs line ~383; a NEW server gets voice-enabled=true). The installer opens TCP only; maybe it should open the UDP port too. -->
- Never turn on `ufw` before allowing SSH, or you lock yourself out of the SSH session. To turn it on: `sudo ufw allow OpenSSH` first, then `sudo ufw enable`, then run `sudo ./mc-agent install` again to add the agent's rules (it is safe to run twice).

### 4.2 The router: let friends in (the game port only)

Only needed if friends outside your house should join. In the router's settings page (a web page at an address like `192.168.1.1`; the sticker on the router has the address and password), find **Port forwarding** (also called "virtual server" or "NAT"), and add:

| Protocol | Port (outside) | Port (inside) | Send to | What for |
|---|---|---|---|---|
| TCP | 25565 | 25565 | the Linux machine's address (step 2) | the game |
| UDP | 25565 | 25565 | the same | voice chat (optional) |

Then your friends join with your **public address**: the number a site like "what is my ip" shows from any PC in your house, or a free dynamic-DNS name (a name that follows your changing address; many routers have a built-in one). Your public address can change when the router restarts; a dynamic-DNS name does not.

- **Do not add any rule for 25590.** That is the Manager's port; someone on the internet who reaches it could try pair codes. The agent also refuses non-home addresses by itself, but two locks are better than one.
- If your internet provider puts you behind "CGNAT" (the router's own "WAN address" differs from the one "what is my ip" shows, or it starts with `100.`), forwarding cannot work: ask the provider for a public address, or use a rented VPS (section 9).
- You do not need to forward anything to use the Manager from inside your house.

You can test the Manager's port from your Windows PC in PowerShell:

```
Test-NetConnection 192.168.1.50 -Port 25590
```

`TcpTestSucceeded : True` means the door is open (for your home network).

## 5. Pair the Server Manager

**Pairing** teaches the Linux machine that your PC is allowed to control it, once. Afterwards the PC remembers the machine and reconnects by itself.

1. Open the Server Manager on your Windows PC (on the same home network).
2. In the left column press **Add Linux host...**
3. Fill in:
   - **Address:** the Linux machine's home-network address (`192.168.1.50`);
   - **Port:** leave `25590`;
   - **Pair code:** the code from the install (`K7QF-2MXD`; upper or lower case, with or without the dash);
   - **Name:** anything you like (for example `server-pc`). It is shown in the list.
4. Press **Pair**. After a few seconds the message line says `Paired with server-pc (key ab12-cd34-ef56-7890). Connecting...`.
5. **Check the fingerprint.** The key in that message must be the same as the **Fingerprint** the install printed (or `sudo mc-agent status` prints). You can look at it again later: click the host's name in the left list, and read the **Agent key** row. If they are the same, you are talking to your own machine. If they differ, see "wrong fingerprint" in section 11.

The pair code is the secret that makes pairing safe:

- it works **once** and only for **30 minutes**;
- after **10 wrong attempts** it stops working altogether;
- without an active code the agent refuses every pairing attempt.

If you are too slow or fail, run `sudo mc-agent pair` on the Linux machine to get a new code.

<!-- TODO(coordinator): the PLAN checklist says "the fingerprint matches" at pairing, but the dialog only shows the fingerprint AFTER pairing (status line, Host page). Confirm this is what we want, or show the fingerprint in the dialog before the user can press Pair (it cannot: the key is learned by the handshake with the code). -->

After pairing, the host appears in the left list with a green dot, and its server `default` below it.

## 6. Your first server

1. Click **default** (under your host's name).
2. The first install already unpacked the server program that the `mc-agent` file carries, so you do **not** need to push a build. (Check: click the host's name in the left list; the **Server build** section says `Installed`.)
3. Click **Start**. The **Console** tab shows the server starting. It is ready when it says `Done` and `Listening on`.
4. Join from the game. From inside your house: **Multiplayer**, **Add Server**, address `192.168.1.50` (the Linux machine's address). Friends outside use your public address or dynamic-DNS name (section 4.2). If your game is an older build than the server, the game offers you the update in-game.
5. In the Console tab you can type any server command in the line at the bottom (for example `op yourname`, `say hello`, `list`). **Stop** saves the world and shuts the server down cleanly; **Restart** does Stop and Start.
6. To change **settings** (the message of the day, difficulty, max players, the extension switches), use the **Properties** and **Extensions** tabs. Press save, then **Restart** for the change to apply. This works exactly as for a server on your own PC.

The game port is in the install summary (`Servers: game port 25565`). To use another one, change `server-port` on the **Properties** tab, restart, and change the `ufw` rule and the router's forwarding to match (section 4).

## 7. Everyday use

### Files

The **Files** tab shows the server's folder on the Linux machine. You can browse, upload files and folders from your PC, download a file, download a folder as a zip, open a text file (such as `ops.txt` or `server.properties`) in the built-in editor and save it, rename, copy, move and delete. Interrupted uploads resume when the connection comes back. The agent refuses a transfer that would leave less than 1 GB of free disk.

### Worlds

The **Worlds** tab lists the worlds on the machine with their sizes. From it you can make a backup now, duplicate a world, delete a world (not while the server runs) and use a world from the next start (**Use it from the next start**: this sets `level-name`).

### Backups and restore

By default the agent backs up the current world **every day at 04:00** (the machine's own clock), keeps the **newest 7**, and **skips a backup when nobody has played** since the last one. Change this on the host page (click the host's name): section **Backups and supervision**, with the fields *Every*, *from*, *keep* and the *Skip a backup when nobody played* box. **Back up now** is on the Worlds tab. The backups are zip files in `/var/lib/mc-agent/backups/<server>/`, one per backup, named `<world>-<date-time>.zip`. The Worlds tab lists them (with **Download...** and **Delete...** buttons), and you can download them to your PC. A backup keeps the world safe from corruption and mistakes, but it lives on the same disk as the world: **copy one to your Windows PC now and then** (a dead disk takes its backups with it).

To **restore**: stop the server, open the **Worlds** tab, find the backup in the list, press **Restore** on it and confirm what the Manager asks. Start the server again.
<!-- TODO(coordinator): the Restore button on the Worlds tab is RM-8 work in progress (today the page says "Restore is not offered"). Confirm the final behaviour (does it ask first, does it keep the old world, does it need the server stopped) and rewrite this paragraph from the real UI. Until it lands the manual way is: stop the server, Files tab, delete or rename the world folder, upload the backup zip and unpack it in the server's folder (zip entries are `<world>/...`). -->

### Updates, and rolling back

A new build of the game and server comes with each new download. To put it on the Linux machine:

1. Install the new build on your PC (the Server Manager comes with it) and restart the Manager.
2. Click the host's name. In the **Server build** section the Manager says `Ready to push: version ...`.
3. Choose **Restart the servers now** (the servers save, the new build is swapped in, and they start again; if one does not come up, everything goes back to the old build by itself) or **At the next server start**. Press **Push build**.
4. **Also send the client update** (a tick box) makes the machine offer the newer game to players who join with an older one.
5. If the new build misbehaves, press **Roll back...** and confirm. It goes back to the build before it. The machine keeps the three newest builds.

The same button updates the **agent** itself: when the build carries a newer `mc-agent`, the agent replaces itself and restarts by itself within seconds (the Manager reconnects, servers that were running start again). If the Manager says *"This agent is too old for updates from here"*, copy the new file to the Linux machine as in section 3.2 and run `sudo ./mc-agent install` again once. It keeps your servers, worlds, keys and pairings. (It restarts the agent, so a running server stops and starts again; it also prints a new pair code, which you can ignore.)

### Auto-restart and start at boot

On the host page, **Backups and supervision**, two boxes are on by default:

- **Restart after a crash:** if the server stops by itself, the agent starts it again after 5 seconds, then 10, 20, 40... up to 5 minutes between tries. After 5 crashes within 15 minutes it gives up, shows `crashed` in the list, and waits for you to press **Start** (look at the Console tab first: something is wrong).
- **Start when the machine boots:** after a reboot or a power cut, a server that was running comes back by itself. **A server you stopped with Stop stays stopped** after a reboot.

You can close the Server Manager and turn your Windows PC off. The server, the backups and the restarts all go on. The Manager reconnects when you open it again.

## 8. Power: a machine that runs all day

A home machine that runs around the clock costs electricity. Two things keep the cost small, and a few BIOS settings make it behave like a real server. (The BIOS, also called UEFI, is the settings screen you reach by pressing a key such as Del, F2 or F12 while the machine starts.)

**Pause When Empty.** The server pauses its world **5 minutes after the last player leaves**. A paused server uses almost no CPU, so the machine can idle (and the fans go quiet). It still answers the server list, so friends see it as online, and when someone joins it wakes up **at once** with no waiting. You find the switch under the name **Pause When Empty** in the server's settings (**Extensions** tab); it is on by default.
<!-- TODO(coordinator): "Pause When Empty" is a PARALLEL SLICE (user 2026-11-27). Check the final name, where the switch lives (Extensions tab? server.properties key?), the default, the 5 minutes, and that the server list still answers and a join is instant. Also what the Console shows while paused. -->

**BIOS tips for a machine without a screen** (a "headless" desktop). The names differ between makers; look for these:

- **Restore on AC power loss** (also "AC Back", "Power On After Power Failure", "After Power Loss"): set it to **Power On** / **Last State**. After a power cut the machine then starts by itself, and the agent starts the server.
- **Boot without a graphics card / keyboard:** set **Halt On** (or "Halt On Errors") to **No Errors** so the machine does not wait for you at "keyboard not found" or "no GPU". On a desktop without a graphics card, a CPU with built-in graphics, or a cheap card, may be needed to boot at all.
- **Fast boot** can be on; **Secure boot** is fine as is for Ubuntu and Debian.
- **Wake-on-LAN** (optional): lets you switch the machine on from another computer on the network with a "magic packet". Turn on **Wake on LAN** (or "Power On By PCI-E / PME") in the BIOS, and on Linux install `ethtool` and run `sudo ethtool -s <network-card> wol g` (the card's name is in `ip link`; the setting is lost at reboot unless you save it). You need a small Wake-on-LAN program on your PC and the machine's *MAC address* (`ip link` shows it). It works over cable only, and only from inside your home network.
- **Automatic updates and reboots:** Ubuntu may reboot after some updates when you enable "unattended upgrades". The agent starts the server again afterwards, but the players are kicked for a minute.
- **A UPS** (a small battery box) is worth it if power cuts are common: a hard power-off can damage a world that was being saved.

## 9. Managing over the internet (a rented VPS)

A **VPS** is a computer you rent in a data centre. It has no home network to be "inside" of, so the agent must accept the Manager from the internet, which the default set-up refuses. Everything else in sections 2 to 8 applies as written (replace "the home-network address" with the VPS's public IP address).

1. **Create the VPS:** x86-64 (not ARM), Ubuntu 22.04 / 24.04 or Debian 12. Most providers log you in as `root` by default and email the password (use `ssh root@<ip>` in section 2, and the commands without `sudo` work the same way).
2. **Install with the internet switch:**

   ```
   chmod +x mc-agent && sudo ./mc-agent install --allow-internet
   ```

   If you installed already, run the same command again (it keeps your servers and pairings), or use the switch on the host page of the Server Manager.
   <!-- TODO(coordinator): `--allow-internet` and the Host-tab switch are part of the parallel LAN-only slice; confirm the flag, that a rerun of install with it keeps the setting, the Host-tab label, and the lines the installer prints. -->
   With the switch on, the installer's `ufw` rule opens **25590 (TCP)** to everyone, and says so.
3. **Open the provider's firewall.** Most providers have a second firewall in front of the machine, on their web page. It is called a *cloud firewall*, *security group* or *network rules*. A VPS created with the default rules usually has only SSH (port 22) open, so add:

   | Protocol | Port | What for |
   |---|---|---|
   | TCP | 22 | SSH (already open; do not close it) |
   | TCP | 25590 | the Server Manager (the agent) |
   | TCP | 25565 | the game |
   | UDP | 25565 | voice chat |

   Allow them from "any" / `0.0.0.0/0`. (If you only ever connect from home, you can restrict 25590 to your home's public IP address, but then it stops working when that address changes.) Some images also come with their own `iptables` rules; if everything else is right and the ports are still closed, ask the provider's support or look at `sudo iptables -L -n`.
4. **Pair** as in section 5, with the VPS's **public** address. The address the installer prints may be a private one (`10.`, `192.168.`); the public one is on the provider's web page.
5. Test from your PC: `Test-NetConnection <public-ip> -Port 25590`.

Because port 25590 is now on the internet, the pair code and the fingerprint matter more: read section 12, never leave a pair code sitting around, and keep the VPS updated (`sudo apt update && sudo apt upgrade`). Use an SSH key instead of a password for the VPS: run `ssh-keygen` in PowerShell, press Enter at every question, and paste the contents of `C:\Users\<you>\.ssh\id_ed25519.pub` into the provider's "SSH keys" box when you create the VPS. **Pause When Empty** matters less on a VPS (you pay for it either way).

If a home machine needs the Manager from outside the house too, do not forward 25590 on the router. Use a VPN into your home network, or the `--allow-internet` switch on a machine you accept to be reachable. <!-- TODO(coordinator): VPN addresses (for example Tailscale 100.64.0.0/10) are probably NOT in the "private" list the LAN-only agent accepts. Check what the fixer decides and say so here. -->

## 10. Moving to another machine, and other changes

- **Moving to a new machine.** Set the new one up as in sections 2 to 5 (it becomes a second host in the Manager; it has its own fingerprint). On the old host, **Files** tab: download the server folder as a zip (or at least the world folder and `server.properties`). On the new host, upload it into its server folder and restart. Check that the world loads, tell your players the new address (and change the router's forwarding to the new machine), then delete the old host: click its name, **Unpair this PC...**.
- **A new PC, or an additional PC.** Run `sudo mc-agent pair` on the Linux machine, then **Add Linux host...** on the new PC with the new code. Every paired PC has full control.
- **A PC is lost or stolen.** On the Linux machine run `sudo mc-agent status` (it lists the paired PCs) and then `sudo mc-agent unpair "NAME"` for that PC, or `sudo mc-agent unpair --all` for all of them (then pair the PCs you still have again). Its open connection closes within 2 seconds. From a working PC you can also click the host's name and **Remove** the lost PC in **Paired PCs**.
- **Unpair this PC** (host page, button **Unpair this PC...**) makes the Linux machine forget this PC. The servers keep running. To use the host again you pair again with a new code.
- **The machine's address changed** (the router gave it a new number). Click the host's name in the Server Manager list and **Unpair this PC...**, then add it again with the new address and a new code (`sudo mc-agent pair`). The better cure is the fixed address of section 2, step 3.
- **Uninstall.** `sudo mc-agent uninstall` stops and removes the service and the program; your servers, worlds, backups and keys stay in `/var/lib/mc-agent`. `sudo mc-agent uninstall --purge` also deletes all of that, after asking you to type the machine's host name. Download what you want to keep first. If you made the shortcut in step 3.4, also run `sudo rm /usr/local/bin/mc-agent`.

## 11. Troubleshooting

| What you see | Likely cause | What to check or do |
|---|---|---|
| `install` says "must be run as root" | You forgot `sudo` | `sudo ./mc-agent install` |
| `install` says "x86-64 Linux only" | ARM machine, or not Linux | `uname -m` must print `x86_64`. Use an Intel / AMD machine |
| `install` says "systemd was not found" | A very minimal image or a container | Use Ubuntu 22.04 / 24.04 or Debian 12 on a normal install. Containers (OpenVZ, LXC without systemd) are not supported |
| `sudo: command not found` | Some Debian images have no sudo | `su -` (the root password), then run the same commands without `sudo`, in the folder that holds the file |
| `Permission denied` from `mc-agent status` or `pair` | Missing `sudo` | The agent's files belong to the `mc-agent` user. Put `sudo` in front |
| `sudo: mc-agent: command not found` | The shortcut of step 3.4 is missing | Run step 3.4, or use the full path: `sudo /var/lib/mc-agent/bin/mc-agent status` |
| "Cannot reach ... (timed out)" when pairing, or the host stays on "Reconnecting" | The Manager does not get to the agent's port. This is the most common problem | 1) Is the agent running? On the Linux machine: `systemctl status mc-agent`. 2) Right address? `hostname -I` on the Linux machine; did the router give it a new one? 3) Are both PCs on the same network (same router; not a guest Wi-Fi, not a VPN, not mobile data)? 4) `sudo ufw status` shows 25590 (4.1)? 5) From your PC: `Test-NetConnection <address> -Port 25590`. 6) For a VPS: the provider's firewall allows TCP 25590 (section 9) |
| The connection is refused or closes at once although the port is open | The agent only accepts home-network addresses, and the Manager's address is not one (another network, a VPN, a VPS) | Use the Manager on the same home network, or install with `--allow-internet` (section 9) |
| "Cannot find ...: ..." | The address is mistyped or the name does not exist | Use the IP address, not a name |
| "Cannot reach ... (connection refused)" | Nothing listens on that port: the agent is stopped, or uses another port | `systemctl status mc-agent`; `sudo mc-agent status` shows the port. `sudo systemctl restart mc-agent` |
| "The host refused: the code is wrong, expired ..." | Typo, code older than 30 minutes, already used, or burnt after 10 wrong tries | `sudo mc-agent pair` prints a new code. Type it exactly (the letters O, I and L are not used: the Manager reads them as 0, 1 and 1) |
| Fingerprint is not the one the install printed | You paired with another machine than you think (wrong address), or the agent was reinstalled with `--purge` and made a new key | Press **Unpair this PC...** on the host page, check the address, run `sudo mc-agent status` on the machine you mean, and pair again. If you do not know why it changed, do not use that host. See section 12 |
| "This PC is not (or no longer) paired with the host, or the host's key changed" | Someone ran `unpair` on the Linux machine, or it was reinstalled with `--purge` | Click the host's name, **Unpair this PC...**, then **Add Linux host...** with a new code from `sudo mc-agent pair` |
| "The agent is too old for this Server Manager: update the agent" | The Manager is newer than the agent on the machine | Copy the `mc-agent` file of the new download to the machine (section 3.2) and run `sudo ./mc-agent install` again |
| "The agent needs a newer Server Manager" | The reverse | Install the newer download on your PC |
| The server will not start, or shows `crashed` | Many causes | Read the **Console** tab first. On the Linux machine: `sudo tail -n 100 /var/lib/mc-agent/servers/default/server.log` (the game's own log) and `journalctl -u mc-agent -e` (the agent's log; `-e` jumps to the end). Common: the port is used by another program (`sudo ss -ltnp \| grep 25565`), out of memory (`free -h`), full disk (below), a world that was changed by hand |
| "this file carries no server build" at install | The file is not the `mc-agent` of the download | Copy the right file (section 3.1) |
| Players inside the house join, friends outside cannot | The router does not forward 25565, or the internet provider uses CGNAT, or the friend has your old public address | Section 4.2. Test with a phone on mobile data |
| Players cannot join, from nowhere | Game port 25565 is closed in `ufw`, or the server is not running | `sudo ufw status`; check the Console says `Listening on` |
| Voice chat does not work | UDP is blocked | Allow UDP 25565 in `ufw` and the router (section 4). Without it, voice uses the slower fallback |
| The server list shows the server "offline" but it is paused | Pause When Empty is on and the server wakes when someone joins | Section 8: a paused server still answers the list. If it shows offline, check the Console and `systemctl status mc-agent` |
| "no_space" in the Manager, uploads refused, or the server stops saving | The disk is full | `df -h` shows the usage. `sudo du -sh /var/lib/mc-agent/* ` shows the big folders. Delete old backups on the **Worlds** tab (or lower *keep* on the host page), delete unused worlds, and trim the logs: `sudo journalctl --vacuum-size=100M`. The agent keeps 1 GB free for itself |
| The host page says "update the agent" or the update does not take | The agent has no update key or is too old | Run `sudo ./mc-agent install` with the new file once (section 7, Updates) |
| I forgot my pair code, or it ran out | Codes last 30 minutes | `sudo mc-agent pair` |
| The machine does not come back after a power cut | The BIOS stays off after power loss | Section 8: set "Restore on AC power loss" to Power On |
| Everything worked, then stopped after the router restarted | The machine got a new address | Section 10: "The machine's address changed" |

**Logs in short:** the **Console** tab (the server's live output; kept up to 20 000 lines while the agent runs), `/var/lib/mc-agent/servers/<name>/server.log` (the server's file log), `journalctl -u mc-agent -e` (the agent itself). <!-- TODO(coordinator): confirm server.log is written by mc_serve in the agent's server folder by default (server-log-times defaults on; serverlog::install writes files.join("server.log")); the agent does not forward the server's output to journalctl. -->

## 12. Security

**What pairing protects.** By default the agent talks only to computers on your home network, and only to the ones you paired. The pair code is used once to set up a private encrypted channel between your PC and the Linux machine; the machine then remembers your PC's key and accepts only paired PCs. Nobody who can see your network traffic can read it or change it, and nobody can join without a code you made. Pairing is *full control*: a paired PC can start and stop the server, read and change every file in the agent's folder, and push a program that runs on the Linux machine (as the `mc-agent` user). So pair only PCs you trust, and remove a PC you no longer use (section 10). Never forward port 25590 on your router; only 25565 faces the internet.

**Keep the pair code secret.** Treat it like a password, even though it lasts only 30 minutes: do not post it in chat, and do not leave a window with it open on a shared screen. If you think someone saw it, run `sudo mc-agent pair` (which replaces the old code) and pair at once. The agent **never runs as root**: it runs as its own user `mc-agent` with no login, with a locked-down service (no new privileges, read-only system, no access to anyone's home folder), so a bug in the server cannot take over the machine. Only `install` and `uninstall` need `sudo`. Keep the machine up to date (`sudo apt update && sudo apt upgrade`).
