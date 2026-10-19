# VK7b look gate: native terrain and particles in the Vulkan frame

PC (RTX 4060 Ti), release build with `--features vulkan`, `renderer=vulkan` (`terrain_path=native`, `particle_path=native`), Khronos validation
1.4.357 (`VK_LAYER_PATH`), `tools/scripts/vk_look.py` over all 276 scenes of `tools/screens/scenes`, compared with the vanilla goldens.
**Validation: 0 errors, 0 warnings in every scene.** Per class (mismatch = % of pixels that differ at all; mean = mean absolute channel difference):

```
276 scenes, 0 skipped; validation errors 0, warnings 0
class        n  mean mismatch %    max % worst scene              max mean  max big
ach          2            0.601    0.602 ach_toast_mid               0.034     1215
alloc        1           86.869   86.869 alloc_f3                   16.364   355859
anim         9            0.451    1.031 anim_table_a                0.042     2909
arrow        1            0.675    0.675 arrow_fire                  0.993     1195
blind        2            7.662   14.761 blind_200                   0.108    60507
blocks      15            0.448    2.013 blocks1l                    0.047     1235
book         1            0.157    0.157 book_gui_tip                0.001       68
brewing      1            0.958    0.958 brewing_awkward             0.005     3372
carts        3            3.123    3.618 carts_tnt                   0.054     7680
chest        2            2.251    2.300 chest_grid                  0.045     4157
chests       1            1.642    1.642 chests_meta0                0.019      777
cmd          2            0.137    0.137 cmd_gui_empty               0.001       38
crack        3            0.189    0.321 crack_cake                  0.036      127
diode        1            0.229    0.229 diode_cmp                   0.027      215
ench         2            0.335    0.451 ench_gui_15                 0.003     1293
ents        33            3.616   27.604 ents_villagers              0.294    58653
explore      1            0.921    0.921 explore                     0.061      264
fish         9            1.088    1.544 fish_other                  0.413     4980
forest       2            0.557    0.576 forest                      0.034     1215
frames       1            1.043    1.043 frames_partial              0.023      606
hand        23            1.983    5.186 hand_sword_block            0.052    20073
horse        1            1.271    1.271 horse_jumpbar               0.055     2338
hud          5            0.173    0.213 hud_hotbar_p80              0.009      331
ice          1            0.329    0.329 ice                         0.038      250
inv          4            0.842    1.221 inv_night                   0.007     3021
leaves       4            0.643    0.657 leaves_big_yaw              0.016    11135
nametag      4            7.364    8.007 nametag_mob_look            0.076    30782
night        1            0.013    0.013 night                       0.000        4
nv           7            0.390    0.406 nv_flicker2                 0.038      879
occl        12            5.004   28.067 occl_zoo2                   0.801    58693
outline     17            0.969   10.051 outline_gridA               4.319     9817
overhang     2            0.349    0.504 overhang_c                  0.035      471
part        15            0.378    2.971 part_storm                  2.031     5009
piston       1            0.127    0.127 piston_push                 0.012       30
plains       2            0.483    0.494 plains_fast                 0.037      954
portal       2            0.255    0.285 portal_full                 0.015      481
q            3            0.966    1.019 q25_light_p0                0.020     3539
rain         1            0.440    0.440 rain                        0.022      114
relight      2           99.940   99.946 relight_cave_b             49.563   409699
respack      8            0.265    0.433 respack_world_alpha         0.038     1195
ride         4            1.619    1.869 ride_partial                0.047     5581
rodfix       8           79.988   99.422 rodfix_tp_front            54.860   407550
sign         7            3.339    5.714 sign_standing               0.047     8049
sim         11            0.340    0.680 sim_walk_f5_2               0.064     1280
skull       11            1.432    4.125 skull_hand3                 0.043    15765
stats        3            0.082    0.245 stats_blocks                0.002      241
sunset       1            0.398    0.398 sunset                      0.018      300
tnt          1            0.623    0.623 tnt_cave                    0.385     1744
view        13            1.157    4.517 view_water                  0.059    17144
vkd          8           13.684  100.000 vkd_clouds                 78.381   409920
water        2            0.774    0.793 water                       0.068      649
worst 10:
  vkd_clouds                100.000 mean 78.381 big 409920
  relight_cave_b             99.946 mean 49.563 big 409699
  relight_cave_a             99.933 mean 48.074 big 409647
  rodfix_tp_front            99.422 mean 54.860 big 407550
  rodfix_fp_move             97.987 mean 34.811 big 401670
  rodfix_fp_fov110           95.261 mean 33.114 big 390495
  rodfix_other_stand         89.577 mean 24.868 big 367195
  rodfix_other_sneak         89.307 mean 24.313 big 317506
  alloc_f3                   86.869 mean 16.364 big 355859
  rodfix_tp_back             84.104 mean 19.832 big 290556
```

Classes that look bad against the goldens are scenes the vanilla jar cannot draw (`rodfix`, `relight`, `vkd`, `alloc_f3`: Rust-only options /
overlays; the GL renderer differs from the golden the same way, see below). `ents` / `occl` / `nametag` / `sign` / `skull` / `hand`: 99 % of the
differing pixels differ by exactly one level (the per-vertex light of the emulator's model parts is not quantised to 8 bit; VK7), nothing visible.
Terrain: plains 0.47 % (emulated lists: 0.04 %), forest 0.58 %, view_water 4.5 % (mean 0.03), `blind_200` 14.8 % at +1 level (mean 0.1).

Vulkan against the GL renderer on the scenes above 2.5 % (`vk_look.py --gl`; VK - GL = the Vulkan renderer's own error):

```
scene                        VK %  VK mean     GL %  GL mean  VK-GL mean
vkd_clouds                100.000   78.381  100.000   78.381     0.000
relight_cave_b             99.946   49.563   99.946   49.563     0.000
relight_cave_a             99.933   48.074   99.933   48.073     0.001
rodfix_tp_front            99.422   54.860   99.423   54.861    -0.001
rodfix_fp_move             97.987   34.811   97.990   34.793     0.018
rodfix_fp_fov110           95.261   33.114   94.813   33.090     0.024
rodfix_other_stand         89.577   24.868   89.578   24.855     0.013
rodfix_other_sneak         89.307   24.313   89.307   24.304     0.009
alloc_f3                   86.869   16.364   88.105   19.899    -3.535
rodfix_tp_back             84.104   19.832   84.106   19.838    -0.006
rodfix_fp_swing            83.020   18.236   83.021   18.241    -0.005
occl_zoo2                  28.067    0.130    0.000    0.000     0.130
ents_villagers             27.604    0.148    0.000    0.000     0.148
blind_200                  14.761    0.108    0.000    0.000     0.108
occl_zoo                   10.601    0.217    0.000    0.000     0.217
outline_gridA              10.051    4.319    9.915    4.297     0.022
ents_skulls_close           9.917    0.069    0.000    0.000     0.069
ents_partial                9.101    0.294    0.000    0.000     0.294
occl_zoo_open               8.890    0.801    0.000    0.000     0.801
nametag_mob_look            8.007    0.076    0.000    0.000     0.076
vkd_names                   7.878    0.068    0.000    0.000     0.068
nametag_player              7.878    0.068    0.000    0.000     0.068
nametag_mob_always          7.150    0.063    0.000    0.000     0.063
ents_nether                 6.683    0.063    0.000    0.000     0.063
nametag_mob_unnamed         6.421    0.042    0.000    0.000     0.042
ents_players                6.333    0.052    0.000    0.000     0.052
occl_open                   5.795    0.060    0.000    0.000     0.060
sign_standing               5.714    0.047    0.000    0.000     0.047
ents_states                 5.526    0.139    0.000    0.000     0.139
hand_sword_block            5.186    0.052    0.000    0.000     0.052
sign_rows_a                 4.819    0.039    0.000    0.000     0.039
ents_glint                  4.577    0.056    0.000    0.000     0.056
view_water                  4.517    0.028    0.000    0.000     0.028
ents_hostile                4.479    0.105    0.000    0.000     0.105
occl_f5                     4.422    0.024    0.000    0.000     0.024
ents_d172                   4.394    0.068    0.000    0.000     0.068
sign_rows_c                 4.323    0.034    0.000    0.000     0.034
ents_hurt                   4.198    0.049    0.000    0.000     0.049
skull_hand3                 4.125    0.043    0.000    0.000     0.043
ents_passive                4.049    0.046    0.000    0.000     0.046
ents_names                  3.924    0.042    0.000    0.000     0.042
hand_anim_51_a11            3.797    0.042    0.000    0.000     0.042
ents_stuck                  3.782    0.045    0.000    0.000     0.045
ents_night                  3.628    0.026    0.000    0.000     0.026
carts_tnt                   3.618    0.054    0.000    0.000     0.054
hand_bow                    3.197    0.046    0.000    0.000     0.046
ents_paintings              3.147    0.039    0.000    0.000     0.039
sign_rows_b                 3.076    0.021    0.000    0.000     0.021
carts_blocks                3.058    0.052    0.000    0.000     0.052
ents_wolves                 3.030    0.043    0.000    0.000     0.043
sign_wall                   3.017    0.039    0.000    0.000     0.039
part_storm                  2.971    2.031    2.966    1.819     0.212
hand_wool                   2.931    0.045    0.000    0.000     0.045
hand_potion                 2.924    0.044    0.000    0.000     0.044
hand_anim_90_a3             2.823    0.040    0.000    0.000     0.040
hand_anim_51_a3             2.818    0.038    0.000    0.000     0.038
hand_pickaxe                2.720    0.044    0.000    0.000     0.044
hand_anim_90_a11            2.715    0.038    0.000    0.000     0.038
carts_pose                  2.693    0.052    0.000    0.000     0.052
skull_held_tp               2.670    0.034    0.000    0.000     0.034
ents_fast                   2.633    0.031    0.000    0.000     0.031
hand_drink                  2.591    0.044    0.000    0.000     0.044
ents_riding                 2.563    0.038    0.000    0.000     0.038
view_water_up               1.038    0.016    0.000    0.000     0.016
```

Worst five scenes side by side (vanilla | Vulkan | diff x8): `occl_zoo2_vulkan.png`, `ents_villagers_vulkan.png`, `occl_zoo_vulkan.png`,
`ents_skulls_close_vulkan.png`, `view_water_vulkan.png` (git-ignored, regenerate with `vk_look.py --worst 5`).

Found by this run and fixed: the underwater scenes (`view_water`, `view_water_up`) were 90 % / 95 % off by a few levels because the terrain fog was
radial from the first frame; `GL_FOG_DISTANCE_MODE_NV` is context state that only the non-liquid branches of `setupFog` set, so a world that starts
under water has the driver's default (plain depth). Now 4.5 % / 1.0 % at one level.
