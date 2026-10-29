# Decisions: TAB-PING, ENDER-GRIEF, SNOWGOLEM-DMG

Branch: worktree-agent-aa2973506dea23135. Three small extensions, one commit each.

## TAB-PING (client)
- Key `tab_ping_number`, default on, Live. It sits on the HUD sub-page of Quality of Life, not on the page itself:
  Quality of Life already holds 12 rows, the limit `mc-settings` tests (a page has at most 12 controls and navs).
- Registry-only key (no typed view, like `option_hints`): the store reads it in `settings_store::tab_ping_number`.
- The number is grey (`§7`), right-aligned 2 px left of the bars, in ms. A ping below 0 shows no number (the bars show the cross).
- Column width: 150 px when on, as far as the screen allows (`min(150, (width - 20) / columns)`). With one or two columns nothing changes.
- The number is dropped when the name leaves no room for it, as the score is.

## ENDER-GRIEF (server)
- Properties key `enderman-griefing`, default `true` (vanilla), Restart. Dedicated only.
- A new dedicated page "Mobs" (`PageId::MobRules`): the Server page already holds 12 rows.
- Off skips the take and place block branch entirely, so no Random draw is made there; mobGriefing off still stops it too.

## SNOWGOLEM-DMG (server)
- The brief named the setting `snow_golem_damage`; server.properties keys are hyphenated, so the key is `snow-golem-damage`.
- Slider 0..20 (half hearts), default 1 for a dedicated server (the file's default), 0 is vanilla.
- The integrated (single-player) server keeps 0: the row is dedicated only, so there is no in-game switch for it.
- Only snowballs a snow golem threw (`ThrownEntity::by_snow_golem`, set when the golem throws: a golem that dies in flight still counts). Players' and dispensed snowballs: vanilla.
- Hits on PathMob (hostile mobs, animals, squid) take the value; a blaze takes `max(3, value)`. Bats and players take nothing extra.
- The mob's armour applies as for any projectile: a zombie (armour 2) takes 23/25 of the value.
