# Server Manager: Windows Firewall rule for mc_serve.exe (2026-10-30)

Findings (code, not testable here): the manager passes `--host 0.0.0.0` by default (profile default), so mc_serve binds
IPv4 any (`Listener::bind`, no dual-stack/`::`); the Studio admin socket is 127.0.0.1:0 (loopback, never prompts). The
manager starts mc_serve hidden (CREATE_NO_WINDOW, piped stdio) and an update replaces the exe at the same path; Windows'
own prompt is per program path and unreliable for a hidden child, a stale Windows-made block rule silently wins. Why a port
change re-prompts could not be reproduced (no oracle); the fix does not depend on it.

Decisions:
- New `crates/server-manager/src/firewall.rs`: reads the inbound rules of the exe (PowerShell `Get-NetFirewallApplicationFilter`,
  locale independent, read only), decides Allowed / Missing / Blocked (a block rule beats an allow rule; a domain-only rule
  does not count), shows our own dialog "Allow (needs admin)" / "Not now" on a server start when other computers are meant to join.
- Allow = ONE elevated `cmd /c netsh ... delete rule name=all dir=in program=<exe> & netsh ... add rule name="MC-RS server (<hash of
  path>)" dir=in action=allow program=<exe> enable=yes profile=private,public` via `Start-Process -Verb RunAs` (UAC). The rule name
  has a hash of the exe path, not the profile name: a program rule is per exe and all profiles share one mc_serve.exe. The
  delete removes every inbound rule of that program path (incl. Windows' own prompt/block rules), only after the user's click.
- No extra TCP port rule: a program rule covers every port/protocol the exe opens (game, query, rcon).
- "Not now" is stored in `firewall.json` next to the manager (exe path + size/FNV-1a fingerprint); asked again after an update
  changed the exe. Rule present = never asked (the rule is keyed by path, so an update keeps it).
- Loopback hosts (`127.*`, `localhost`, `::1`, empty) never ask. Item 2 (bind 0.0.0.0): already the manager default; an empty
  host stays loopback (user-visible choice on the Properties tab), unchanged.
- Console tab: line "Firewall: allowed / not allowed - Allow... / blocked / could not be checked". Non-Windows: hidden.
- Not changed: the user's firewall (never touched by the agent); the Windows-only calls are cfg(windows), untested in CI.
