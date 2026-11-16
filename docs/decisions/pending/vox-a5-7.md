# vox-a5-7: 1.14-style villager UI (2026-11-16)

- Look: no new assets. The Ledger and the setup screen use `vox_panel.rs` (flat fills in vanilla's container colours, the same bevelled panel as the trading screen's
  fallback, the modern scroll handle, tick/cross boxes). The trading screen already was the 1.14 layout with the backports' sprites; it gets the XP bar from Progress.
- Ledger = one 276 x 196 panel, icon tabs sticking out over its top edge (emerald, golden apple, villager egg, chest, iron sword, name tag, book). New tab **Happiness**
  (the three parts with their have / want inputs as a list; the Overview keeps three short bars + the A4-1 hover). Economy shows only with the `VILLAGE_WORK` Ui flag,
  Happiness only with a Happy message of this village, History as before.
- Need icons are 9 x 9 green / red / amber boxes with a tick or cross, not item icons per need (items cannot be drawn at 9 px); the hover tooltip names the need. Pips
  and the villager's workstation block icon are on each row.
- Economy rows show up to 6 store stacks (slot frames, counts) and a `->` for a carrier on the way. The server never sets `carrying` yet (A5-3 owns deliveries).
- Server (`vox_net.rs`): Progress is sent with the trader window (and after each trade): `xp` = `VoxVillager.xp`, bounds from `level_xp`, `locked` = XP full and a need of
  the next level unmet, `needs` = the unmet needs with have/want 0 (no counts exist yet: A5-6 can fill them). Stores: Ask STORES answers for the village of the open
  Ledger UI (`Player.vox_ledger_village`, shares the 5-tick Inspect throttle); the trader's own store (same message, one row) goes out with the trade window. Both only
  with `vox-village-work` on.
- Village tab of the trading screen: the three part lines became bars on the right, plus the villager's station store as up to 7 slots (read-only).
- Demo scenes (no server): `mc-client --open vox:ledger[:overview|happiness|villagers|economy|guards|people|history]`, `--open vox:setup`. The trading screen needs a
  trader window: use the scripted `goto:villager|use|untilopen` route against a local server with the overhaul on.
