# vox-one-switch (user 2026-11-18)

Request: the ten villager switches become ONE setting, Villager Overhaul; the nine parts are customization inside it.

## What changed
- `mc-settings`: `Setting.parent: Option<&str>` (new; `.parent(key)` also sets `needs`), `Setting::is_sub_option()`, `sub_options(key)`.
  The registry already had `needs` (greyed while the other toggle is off); `parent` adds "not a top-level row". Nine rows
  (`vox_levels`, `vox_economy`, `vox_happiness`, `vox_guards`, `vox_patrols`, `vox_cleric_magic`, `vox_village_life`, `vox_hostile`,
  `vox_village_work`) have `parent = villager_overhaul`; `vox_patrols` still also needs `vox_guards`.
- Keys, defaults (all on), server keys / SP switches, files, `server.properties`: unchanged. Off = the master off still turns all of it off.
- New row `villager_editor` ("Customize Villagers...", `Control::Editor("villagers")`, no value, needs the overhaul), same pattern as
  `voice_editor` / `inv_sort_editor`.

## Where the sub-options appear
- Game (Gameplay > Villagers): the list shows Villager Overhaul and "Customize Villagers...". That opens `villager_screen.rs`: the overhaul switch
  full width, the nine parts in two columns below it, greyed while the overhaul is off. Search still finds a part (by label / description) and
  Defaults on the page also resets the parts.
- Launcher (Extensions > Villagers): the overhaul checkbox, a collapsed "Customize" fold-out under it with the nine parts (disabled while off).
  The editor row is not shown there. Page Defaults still covers all keys.
- Server Manager (Extensions > Switches > Villagers): the group shows "Villagers (1)" with the overhaul row and a "Customize" fold-out (opens while a
  search hits a part; "(N changed)" in its title); parts greyed while the overhaul is off. Group Reset / changed counts still cover all ten keys.
  The raw `server.properties` category tree (Props tab) is unchanged: it is the key editor and lists every key.
- World Studio lists no villager switches; nothing to change.

## Decisions
- "Customize" in the game is a window (like Music & Sounds), not an inline expander: the big list has one control per row.
- No COMPAT bump: no block / item / packet / world format change.
