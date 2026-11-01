## D-pending: trapped chest "does not update while open" is vanilla (hoppers are switched off by the viewed chest)

**Report (user playtest):** with a trapped chest (146) open, item changes do not show until it is closed and opened again;
normal chests (54) update live.

**Finding:** not a port bug. Two new probe variants, `chesttrap` (trapped chests) and `chestnorm` (the same script over normal
chests), `oracle/java/server-src/oracle/ScenarioChesttrap.java` / `ScenarioChestnorm.java`, suites `worldchesttrap` /
`worldchestnorm`: a single and a double chest, two viewers (the second joins at 40), stacks moved by either viewer, stacks put in
by the server between ticks, and a hopper beside each chest fed from a normal chest above it. The Rust server matches the original
packet for packet in both (`oracle_chesttrap`, `oracle_chestnorm`, 100 ticks, both connections).

What the original does: the slot packets (103) of an open trapped chest go to every viewer exactly as for a normal chest (viewer
clicks reach the other viewer the next tick; the server-side stacks at tick 90 reach both). The difference is the hoppers: a
viewed trapped chest emits redstone power (`isProvidingWeakPower` = viewer count) into every neighbour, so a hopper next to it is
powered (meta bit 8) and stops. With normal chests the hopper delivers every 8 ticks while the window is open; with trapped chests
it delivers nothing until the last viewer closes (golden dbg lines: S 12x3 at 56..96 normal, none between 36 and 58 / 60 and 98
trapped). Automation into a trapped chest therefore only appears after close and reopen, which is the reported symptom. The Rust
game reproduces it (hoppers.rs reads the power, chest_viewer notifies the neighbours).

**Left:** if the user's case is not hopper/automation-fed (a viewer's own click or a second viewer's click not showing), it is
not reproduced; ask for the setup. No code change.

**Alternatives:** an extension that keeps a viewed trapped chest from powering hoppers would change vanilla redstone; needs a
setting and the user's decision.
