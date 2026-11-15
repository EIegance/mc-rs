# VOX A4-0 / A4-1 "why is my village unhappy", builder decisions 2026-11-14

User (2026-11-14): alpha 4 starts with the feedback; no need counts on the Overview, no "show me" outline (round 17). Spec: proposal
`U:/mcwt/reports/vox-alpha4-proposal.md`; the decision is in `docs/extensions/villagers/PLAN.md` section 8. COMPAT 34 -> 35.

Decisions (the spec left them open):
- **Messages instead of changed ones.** New kinds 10 Happy, 11 Price, 12 History, 13 Ui; Hello / Offers / Needs / VillageInfo keep their bytes (an older client
  ignores a kind it does not know). Ui carries the three switch flags because a client-only tooltip cannot read `villagers.properties`; no Ui message = no
  tooltips (an older server).
- **Three keys, all default on** (`ui.happy-parts`, `ui.need-hints`, `ui.price-breakdown`, section "Village UI"): the user asked for the explanations, and each
  is a hover or a split line, so the vanilla layout is unchanged. They can be switched off per server. Off = the alpha 3 screens, byte for byte.
- **The parts add up.** The three parts are rounded with largest remainders to sum to the stored total (`HappyParts::rounded`); a Happy message whose parts do not
  add up to the shown happiness (stale, another village) is not used by the client.
- **Inputs are runtime** (`VoxVillage.happy_input`, set by the dawn job, not saved: no save format change). A loaded world shows the one-number line until its
  first dawn. Jukebox and garden are `false` / 0 in the dawn job today (never counted), so the tooltip shows them red; counting them is not part of this slice.
- **Price steps in tenths**, cumulative-rounded so base + steps = the price the offer asks, exactly. The last step (stranger fee, or "Rounding" for a member)
  carries the rounding. VOX has no reputation (member / stranger only) and the level factor is not applied by `priced_offer`, so neither is a line.
- **History (kind 12)** is defined and tested on the wire only; A4-2 fills it, A4-1 draws no tab (the proposal assigns the chronicle to A4-2).
- Villagers tab order: most unmet need marks first, the server's order among equals; need tooltips use the villager's own hint only when its Needs message is the
  one the Ledger last asked for (the selected villager), else the generic fix text.
- No screenshot: the PC GPU run needs a local client build (never cargo on the PC); the UI is described in PLAN section 8.
