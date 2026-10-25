## D-pending: Anti-Aliasing row moved from Video to Video > Details (INTEG-4)

What: the `antialiasing` registry row (AA-1) is on the Details page (`Video > Details`), not on the Video page.
Why: after the merge the Video page holds 13 controls and navs (12 from the base plus the new row); the page-size rule is at most 12 (`a_page_has_at_most_twelve_controls_and_navs`, the client screen fit test). Details holds 7.
Alternatives: move another Video row (biome_blend, skin_transparency) to Details; add a fourth level. Rejected: moving a base row changes its page for existing users' menus without a reason; a new level is a design change.
Evidence: `remote.py test` mc-settings + client settings tests fail with 13 controls on Video before the change and pass after it.
Revisit: when the Video page gets a new row, consider AA back on Video if the page is re-balanced.
