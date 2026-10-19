# N1 look gate: native (instanced) entities vs the emulated path and the vanilla goldens

PC (RTX 4060 Ti), release build with `--features vulkan`, `renderer=vulkan`, Khronos validation 1.4.357 (`VK_LAYER_PATH`), `tools/scripts/n1_look.py --validation`
(every scene with a model part in it: ents_*, occl_zoo*, nametag*, ride_*, horse*, skull*, sign_*, chest*, carts*, arrow*, fish*, hand_*, stats_*, ach_*: 107 scenes).
Each scene is drawn with `entity_path=emulated` and `entity_path=native`; `emu %` / `nat %` = pixels differing from the vanilla golden, `n-vs-e` = native against emulated.

**Result: native and emulated pictures are byte-identical in all 107 scenes (n-vs-e 0.000 %, max channel difference 0); validation 0 errors / 0 warnings in all.**
The distance to vanilla is therefore the one of the emulated path (VK7: the one-level rounding of the per-vertex light; `ents_villagers` 27.6 %, `occl_zoo2` 28.1 %, mean 0.13-0.15).
The worst five by native-vs-emulated mismatch are all 0.000 %; their side-by-sides (vanilla | emulated | native | difference x16) are the git-ignored PNGs in this folder.
`skull_gui*` differed (0.089 %) before the part's display-list side effect (the current normal and texture coordinate) was reproduced; see the note.

```
scene                    emu %   nat % | n-vs-e %    mean  max     big  validation
ach_toast_full           0.600   0.600 |    0.000  0.0000    0       0  0 errors, 0 warnings
ach_toast_mid            0.602   0.602 |    0.000  0.0000    0       0  0 errors, 0 warnings
arrow_fire               0.675   0.675 |    0.000  0.0000    0       0  0 errors, 0 warnings
carts_blocks             3.058   3.058 |    0.000  0.0000    0       0  0 errors, 0 warnings
carts_pose               2.693   2.693 |    0.000  0.0000    0       0  0 errors, 0 warnings
carts_tnt                3.618   3.618 |    0.000  0.0000    0       0  0 errors, 0 warnings
chest_grid               2.300   2.300 |    0.000  0.0000    0       0  0 errors, 0 warnings
chest_open               2.202   2.202 |    0.000  0.0000    0       0  0 errors, 0 warnings
chests_meta0             1.642   1.642 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_d172                4.394   4.394 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_end                 0.493   0.493 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_falling             0.185   0.185 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_falling_night       0.239   0.239 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_falling_partial     0.196   0.196 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_far                 0.224   0.224 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_fast                2.633   2.633 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_fireball_close      0.121   0.121 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_glint               4.577   4.577 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_horses              1.904   1.904 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_hostile             4.479   4.479 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_hurt                4.198   4.198 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_invisible           2.313   2.313 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_items               0.505   0.505 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_lead                0.957   0.957 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_misc                0.380   0.380 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_names               3.924   3.924 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_nether              6.683   6.683 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_night               3.628   3.628 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_paintings           3.147   3.147 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_partial             9.101   9.101 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_passive             4.049   4.049 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_players             6.333   6.333 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_projectile          0.205   0.205 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_riding              2.563   2.563 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_skulls              1.366   1.366 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_skulls_close        9.917   9.917 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_states              5.526   5.526 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_stuck               3.782   3.782 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_thrown              0.199   0.199 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_thrown_close        0.478   0.478 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_villagers          27.604  27.604 |    0.000  0.0000    0       0  0 errors, 0 warnings
ents_wolves              3.030   3.030 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_bobber_close        0.793   0.793 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_cast_fp             1.223   1.223 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_cast_fp_swing       0.793   0.793 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_cast_tp             0.974   0.974 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_cast_tp_front       1.457   1.457 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_move_fp             0.606   0.606 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_move_tp             0.948   0.948 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_move_tp_front       1.457   1.457 |    0.000  0.0000    0       0  0 errors, 0 warnings
fish_other               1.544   1.544 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_anim_51_a11         3.797   3.797 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_anim_51_a3          2.818   2.818 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_anim_90_a11         2.715   2.715 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_anim_90_a3          2.823   2.823 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_bow                 3.197   3.197 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_bow_pull0           1.598   1.598 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_bow_pull2           0.290   0.290 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_chest               0.964   0.964 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_drink               2.591   2.591 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_eat                 2.076   2.076 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_empty               0.286   0.286 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_leather             0.954   0.954 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_pickaxe             2.720   2.720 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_potion              2.924   2.924 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_rod                 1.016   1.016 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_stone               2.322   2.322 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_swing_empty         0.289   0.289 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_swing_stone         1.069   1.069 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_swing_sword         0.862   0.862 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_sword               1.059   1.059 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_sword_block         5.186   5.186 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_torch               1.132   1.132 |    0.000  0.0000    0       0  0 errors, 0 warnings
hand_wool                2.931   2.931 |    0.000  0.0000    0       0  0 errors, 0 warnings
horse_jumpbar            1.271   1.271 |    0.000  0.0000    0       0  0 errors, 0 warnings
nametag_mob_always       7.150   7.150 |    0.000  0.0000    0       0  0 errors, 0 warnings
nametag_mob_look         8.007   8.007 |    0.000  0.0000    0       0  0 errors, 0 warnings
nametag_mob_unnamed      6.421   6.421 |    0.000  0.0000    0       0  0 errors, 0 warnings
nametag_player           7.878   7.878 |    0.000  0.0000    0       0  0 errors, 0 warnings
occl_zoo                10.601  10.601 |    0.000  0.0000    0       0  0 errors, 0 warnings
occl_zoo2               28.067  28.067 |    0.000  0.0000    0       0  0 errors, 0 warnings
occl_zoo_open            8.890   8.890 |    0.000  0.0000    0       0  0 errors, 0 warnings
ride_f5_cart             1.379   1.379 |    0.000  0.0000    0       0  0 errors, 0 warnings
ride_f5_horse            1.769   1.769 |    0.000  0.0000    0       0  0 errors, 0 warnings
ride_partial             1.869   1.869 |    0.000  0.0000    0       0  0 errors, 0 warnings
ride_partial_pig         1.460   1.460 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_edit                1.860   1.860 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_edit_wall           0.564   0.564 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_rows_a              4.819   4.819 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_rows_b              3.076   3.076 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_rows_c              4.323   4.323 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_standing            5.714   5.714 |    0.000  0.0000    0       0  0 errors, 0 warnings
sign_wall                3.017   3.017 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_gui                0.847   0.847 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_gui_tip            0.259   0.259 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_gui_tip2           0.258   0.258 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_hand0              1.866   1.866 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_hand1              0.761   0.761 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_hand2              2.052   2.052 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_hand3              4.125   4.125 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_hand4              2.213   2.213 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_held_tp            2.670   2.670 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_items              0.234   0.234 |    0.000  0.0000    0       0  0 errors, 0 warnings
skull_walls              0.471   0.471 |    0.000  0.0000    0       0  0 errors, 0 warnings
stats_blocks             0.245   0.245 |    0.000  0.0000    0       0  0 errors, 0 warnings
stats_general            0.000   0.000 |    0.000  0.0000    0       0  0 errors, 0 warnings
stats_items              0.000   0.000 |    0.000  0.0000    0       0  0 errors, 0 warnings
```
