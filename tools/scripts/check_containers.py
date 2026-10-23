"""Container audit over the network (docs/decisions/pending/container-audit.md): the same scripted client (every click mode of the container
screen: left / right, shift, number keys, middle, drop, drag, double click, a click outside) runs against `mc_serve` or Mojang's ORIGINAL
1.6.4 server (`--server original`, loopback, offline accounts only) in one window of each kind. What it checks, per container:

  * no transaction is refused (a refusal = the client's prediction of `slotClick` differs from the server's: the client prints
    `transaction N of window W refused by the server`);
  * the client's inventory at the end is the server's (a second session of the same player prints the server's own window 0);
  * a transcript (`run/containers-<server>.json`: after each click group the client's window 0 slots from 5 up, the open window's slots, the
    cursor) so that two runs can be compared: `--compare run/containers-rust.json run/containers-original.json` prints every difference.

    python -I tools/scripts/check_containers.py [--server rust|original] [--only chest,furnace,...] [--no-build]
    python -I tools/scripts/check_containers.py --compare A.json B.json
Output: run/containers-<server>/<scenario>/{server.log,*.log}, run/containers-<server>.json.
"""
import argparse
import json
import re
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as M  # noqa: E402

OUT = -999


def C(slot, button=0, mode=0):
    return f"click:{slot},{button},{mode}"


def drag(slots, right=False):
    """A click drag (mode 5) of the cursor stack over `slots`: stage 0 (outside), stage 1 per slot, stage 2 (outside)."""
    m = 1 if right else 0
    out = [C(OUT, 0 | m << 2, 5)]
    out += [C(s, 1 | m << 2, 5) for s in slots]
    out.append(C(OUT, 2 | m << 2, 5))
    return out


# the centres of the blocks of `mp_containers` (the standing spot is 272.5, 262.5; the eye is at 5.62)
M.CENTRES.update({
    "dchest": (275.5, 4.5, 263.5),
    "ender": (269.5, 4.5, 261.5),
    "beacon": (269.5, 4.5, 264.5),
    "dropper": (273.5, 4.5, 265.5),
    "cartchest": (272.5, 4.35, 264.2),
    "carthopper": (271.3, 4.35, 262.3),
})

STAND_ITEMS = [(4, 64), (5, 16), (265, 10), (280, 40), (276, 1), (260, 5), (35, 20), (35, 10, 14), (332, 16)]


def plain_groups(n, drops):
    """The clicks of a container of `n` slots with nothing special (chest, ender chest, dispenser, hopper, a minecart's chest ...): the
    player's main slots follow (n .. n+26), the hotbar (n+27 .. n+35) holds STAND_ITEMS (cobblestone, planks, iron, sticks, a sword, apples,
    white wool, red wool, snowballs)."""
    h = n + 27
    k = lambda i: i % n
    park = n + 26
    g = []
    g.append(("shiftin", [C(h, 0, 1), C(h + 1, 0, 1), C(h + 2, 0, 1), C(h + 3, 0, 1), C(h + 8, 0, 1)]))
    g.append(("pickplace", [C(h + 4), C(n - 1), C(n - 1), C(h + 4), C(h + 5), C(k(6)), C(k(6), 1), C(h + 5)]))
    g.append(("rightclicks", [C(0, 1), C(k(2)), C(k(2), 1), C(k(3), 1), C(k(3)), C(0), C(k(2)), C(k(3)), C(park)]))
    g.append(("numkeys", [C(k(1), 3, 2), C(k(0), 6, 2), C(n - 1, 8, 2), C(k(4), 4, 2), C(n - 1, 8, 2)]))
    g.append(("dragleft", [C(h + 6), *drag([k(4), k(5), k(6), k(7)]), C(park)]))
    g.append(("dragright", [C(h + 7), *drag([k(8), k(9), k(10)], right=True), C(park)]))
    g.append(("double", [C(h + 6), C(h + 6, 0, 6), C(park)]))
    g.append(("middle", [C(0, 2, 3), C(h, 2, 3)]))
    g.append(("shiftout", [C(0, 0, 1), C(1, 0, 1), C(2, 0, 1), C(k(3), 0, 1), C(k(4), 0, 1)]))
    g.append(("shifthb", [C(n + 3, 0, 1), C(n + 4, 0, 1), C(n + 5, 0, 1)]))
    if drops:
        g.append(("drops", [C(k(2), 0, 4), C(k(3), 1, 4), C(h + 2, 0, 4), C(h + 3, 1, 4), C(h + 6), C(OUT, 1), C(OUT, 0)]))
    return g


def furnace_groups():
    # menu: 0 input, 1 fuel, 2 output, 3-29 main, 30-38 hotbar: cobble, planks, coal, iron ore, sticks, raw pork, sword, apples, lava bucket
    return [
        ("rules", [C(37), C(2), C(1), C(0), C(0), C(37), C(36), C(1), C(0), C(0), C(36)]),
        ("numkeys", [C(2, 3, 2), C(1, 2, 2), C(0, 5, 2), C(1, 2, 2), C(0, 5, 2)]),
        ("dragfuel", [C(31), *drag([0, 1]), C(31), *drag([1, 0, 2], right=True), C(31)]),
        ("shiftin", [C(30, 0, 1), C(32, 0, 1), C(33, 0, 1), C(31, 0, 1), C(34, 0, 1), C(35, 0, 1), C(36, 0, 1), C(38, 0, 1)]),
        ("shiftout", [C(0, 0, 1), C(1, 0, 1)]),
        ("double", [C(3), C(3, 0, 6), C(3)]),
        ("again", [C(30, 0, 1), C(31, 0, 1), C(32, 0, 1), C(33, 0, 1)]),
    ]


def brewing_groups():
    # menu: 0-2 bottles, 3 ingredient, 4-30 main, 31-39 hotbar: water bottles x3, nether wart, glass bottles, sugar, spider eyes, sword, apples, wool, regeneration potion
    return [
        ("rules", [C(37), C(0), C(3), C(0), C(37), C(31), C(0), C(0), C(31), C(32), C(3), C(3), C(32)]),
        ("numkeys", [C(0, 1, 2), C(3, 3, 2), C(2, 8, 2), C(1, 0, 2), C(3, 3, 2), C(0, 1, 2)]),
        ("shiftin", [C(31, 0, 1), C(32, 0, 1), C(33, 0, 1), C(34, 0, 1), C(35, 0, 1), C(39, 0, 1), C(36, 0, 1), C(37, 0, 1)]),
        ("dragpotions", [C(31), *drag([0, 1, 2]), C(31)]),
        ("shiftout", [C(3, 0, 1), C(0, 0, 1), C(1, 0, 1), C(2, 0, 1)]),
        ("double", [C(31), C(31, 0, 6), C(31)]),
    ]


def enchant_groups():
    # menu: 0 item, 1-27 main, 28-36 hotbar: iron sword, diamond pickaxe, 3 books, bow, sticks, apples, leather helmet, cobble, wool
    return [
        ("shiftin", [C(28, 0, 1), C(29, 0, 1)]),
        ("costs", ["wait:12"]),
        ("rules", [C(30), C(0), C(0), C(30)]),
        ("numkeys", [C(0, 3, 2), C(0, 5, 2), C(0, 3, 2)]),
        ("button", ["screen:enchant:0", "wait:15"]),
        ("shiftout", [C(0, 0, 1)]),
        ("again", [C(31, 0, 1), "wait:12", "screen:enchant:1", "wait:15", C(0, 0, 0), C(1, 0, 0)]),
        ("drag", [C(33), *drag([0, 1, 2]), C(34)]),
    ]


def anvil_groups():
    # menu: 0, 1 inputs, 2 result, 3-29 main, 30-38 hotbar: iron sword, damaged iron sword, ingots, diamond sword, book, apples, cobble, sticks, wool
    return [
        ("sword", [C(30, 0, 1), "key:48:98", "wait:12"]),
        ("take", [C(2), C(33), "wait:8"]),
        ("repair", [C(31, 0, 1), C(32, 0, 1), "wait:12"]),
        ("shifttake", [C(2, 0, 1), "wait:8"]),
        ("rules", [C(36), C(2), C(0), C(0), C(36), C(35), C(1), C(1), C(35)]),
        ("numkeys", [C(2, 3, 2), C(0, 4, 2), C(1, 5, 2), C(0, 4, 2), C(1, 5, 2)]),
        ("books", [C(34, 0, 1), C(33, 0, 1), "wait:12", C(2, 0, 1), "wait:8"]),
        ("shiftout", [C(0, 0, 1), C(1, 0, 1)]),
    ]


def beacon_groups():
    # menu: 0 payment, 1-27 main, 28-36 hotbar: iron ingots x5, diamonds x2, emeralds x2, gold x3, cobble, apples, sword, sticks, wool
    return [
        ("rules", [C(32), C(0), C(0), C(32), C(30), C(0), C(0), C(30)]),
        ("numkeys", [C(0, 1, 2), C(0, 4, 2), C(0, 1, 2), C(0, 0, 2)]),
        ("shiftin", [C(28, 0, 1), C(29, 0, 1), C(30, 0, 1), C(31, 0, 1)]),
        ("dragpay", [C(31), *drag([0, 3]), C(31)]),
        ("double", [C(28), C(28, 0, 6), C(28)]),
        ("shiftout", [C(0, 0, 1)]),
        ("pay", [C(28, 0, 1), "wait:6", "screen:beacon:1,0", "wait:20"]),
    ]


def workbench_groups(drops):
    # menu: 0 result, 1-9 grid, 10-36 main, 37-45 hotbar: planks x64, logs x8, sticks, cobble, white wool, red wool, two damaged swords, diamonds
    g = [
        ("log", [C(38), C(1, 1), C(38), C(0, 0, 1), C(0, 0, 1)]),
        ("square", [C(37), *drag([1, 2, 4, 5]), C(37)]),
        ("table", [C(0), C(10), C(0, 0, 1), C(0, 0, 1)]),
        ("sticks", [C(37), C(1, 1), C(4, 1), C(37), C(0, 0, 0), C(11), C(0, 0, 1)]),
        ("repair", [C(43), C(1), C(44), C(2), C(0), C(12)]),
        ("resultnum", [C(37), C(1, 1), C(4, 1), C(37), C(0, 3, 2), C(0, 8, 2), C(0, 2, 2)]),
        ("gridnum", [C(1, 4, 2), C(1, 0, 2), C(5, 2, 2)]),
        ("double", [C(37), C(37, 0, 6), C(37)]),
        ("rightdrag", [C(37), *drag([1, 2, 3, 4, 5, 6], right=True), C(37)]),
        ("shiftout", [C(1, 0, 1), C(2, 0, 1), C(4, 0, 1), C(5, 0, 1), C(3, 0, 1)]),
    ]
    if drops:
        g.append(("drops", [C(37), C(1, 1), C(4, 1), C(37), C(0, 0, 4), C(0, 1, 4), C(1, 0, 4), C(OUT, 0), C(OUT, 1)]))
    return g


def trader_groups():
    # menu: 0, 1 payments, 2 result, 3-29 main, 30-38 hotbar: cobble x64, sticks x40, coal x16, planks x16, sword, apples, white wool, snowballs, iron.
    # The villager's offers: 8 cobblestone -> 1 emerald (7 uses), 2 sticks + 1 coal -> 1 diamond (7 uses); `page:N` selects (MC|TrSel).
    return [
        ("cobble", [C(30), C(0), C(2)]),
        ("shifttrade", [C(2, 0, 1)]),
        ("rules", [C(31), C(1), C(0), C(0), C(31), C(33), C(2), C(0), C(33)]),
        ("offer2", ["page:1", "wait:6", C(31), C(0, 1), C(0, 1), C(31), C(32), C(1, 1), C(32), C(2), C(3)]),
        ("numkeys", [C(0, 3, 2), C(1, 4, 2), C(2, 5, 2), C(0, 3, 2), C(1, 4, 2)]),
        ("shiftin", [C(30, 0, 1), C(31, 0, 1), C(32, 0, 1), C(33, 0, 1), C(37, 0, 1), C(38, 0, 1)]),
        ("shiftout", [C(0, 0, 1), C(1, 0, 1), C(2, 0, 1)]),
        ("dragpay", [C(30), *drag([0, 1]), C(31), *drag([0, 1], right=True), C(30)]),
        ("double", [C(30), C(30, 0, 6), C(30)]),
        ("middle", [C(0, 2, 3), C(31, 2, 3)]),
        ("drop", [C(0, 0, 4), C(30, 0, 4), C(31, 1, 4)]),
    ]


def player_groups():
    # menu: 0 result, 1-4 grid, 5-8 armour, 9-35 main, 36-44 hotbar: leather helmet, leather tunic, iron boots, pumpkin, diamond helmet, planks, sword, sticks, cobble
    return [
        ("shiftarmor", [C(36, 0, 1), C(37, 0, 1), C(38, 0, 1), C(39, 0, 1), C(40, 0, 1)]),
        ("rules", [C(41), C(6), C(5), C(8), C(5), C(41)]),
        ("numkeys", [C(7, 5, 2), C(7, 0, 2), C(5, 3, 2), C(6, 6, 2), C(8, 8, 2), C(5, 3, 2)]),
        ("shiftoutarmor", [C(5, 0, 1), C(6, 0, 1), C(8, 0, 1)]),
        ("grid", [C(41), *drag([1, 2, 3, 4]), C(41), C(0, 0, 1)]),
        ("gridsticks", [C(41), C(1, 1), C(3, 1), C(41), C(0, 0), C(9)]),
        ("double", [C(44), C(44, 0, 6), C(44)]),
        ("dragarmor", [C(42), *drag([5, 6, 7, 8]), C(42)]),
    ]


def armor_groups():
    # menu: 0 result, 1-4 grid, 5-8 armour, 9-35 main, 36-44 hotbar: iron tunic, leather tunic, diamond helmet, iron helmet, iron boots, leather boots, pumpkin, apples, stone
    return [
        ("wear", [C(36), C(6), C(40), C(8), C(8)]),
        ("swapchest", [C(6, 1, 2)]),
        ("emptyhead", [C(5, 2, 2)]),
        ("swaphead", [C(5, 3, 2)]),
        ("boots", [C(8, 5, 2), C(8, 4, 2)]),
        ("pumpkin", [C(5, 6, 2)]),
        ("wrong", [C(6, 7, 2), C(7, 7, 2), C(8, 8, 2)]),
        ("back", [C(5, 0, 2), C(6, 1, 2), C(8, 2, 2), C(5, 6, 2)]),
        ("shiftsame", [C(36, 0, 1), C(37, 0, 1), C(38, 0, 1), C(39, 0, 1), C(40, 0, 1), C(41, 0, 1), C(42, 0, 1)]),
    ]


def table_cost(offer):
    """`ench_ext::table::table_cost` with the default Config (1 level at offer 1, 10 at offer 30): the levels an option of that offer level takes."""
    l = max(1, min(30, offer))
    return (2 * (29 * 1 + 9 * (l - 1)) + 29) // 58


def enchantx_groups():
    # menu (the rework's table of an ext-capable client): 0 item, 1-27 main, 28-36 hotbar, 37 lapis: iron pickaxe, diamond pickaxe, 8 lapis lazuli, ...
    return [
        ("shiftin", [C(28, 0, 1), "wait:6", C(30, 0, 1), "wait:6"]),
        ("costs", ["wait:12"]),
        ("button", ["screen:enchant:0", "wait:15"]),
        ("rules", [C(29), C(37), C(37), C(29)]),
        ("shiftout", [C(0, 0, 1), C(37, 0, 1)]),
    ]


def anvilx_groups():
    # menu: 0, 1 inputs, 2 result, 3-29 main, 30-38 hotbar: a diamond pickaxe with 700 damage, 16 diamonds
    return [
        ("load", [C(30, 0, 1), C(31, 0, 1), "wait:14"]),
        ("take", [C(2, 0, 1), "wait:10"]),
    ]


def check_enchantx(run, d, text):
    """The rework's table with the Rust client: the lapis slot (37) carries the lapis, the click takes exactly the levels and lapis the Config
    asks (default: option 0 = 1 lapis and `table_cost(offer)` levels), the item is enchanted (no offers any more)."""
    costs = re.search(r"dump costs: .* ench=\[(\d+), (\d+), (\d+)\]", text)
    after = re.search(r"dump button: .* ench=\[(\d+), (\d+), (\d+)\]", text)
    run.check(bool(costs and after), "enchantx: the dumps carry the offers")
    if not (costs and after):
        return
    offers = [int(x) for x in costs.groups()]
    run.check(d["costs"]["open"].get("37") == "351*8@4" and d["costs"]["open"].get("0", "").startswith("267*1"), f"enchantx: the item and the 8 lapis are in the table ({d['costs']['open'].get('0')}, {d['costs']['open'].get('37')})")
    run.check(offers[0] > 0, f"enchantx: the table offers {offers}")
    lv0, lv1 = d["costs"]["xp"][1], d["button"]["xp"][1]
    run.check(lv0 == 30, f"enchantx: 30 levels before ({lv0})")
    run.check(lv0 - lv1 == table_cost(offers[0]), f"enchantx: option 0 of offer {offers[0]} took {lv0 - lv1} levels (want {table_cost(offers[0])})")
    run.check(d["button"]["open"].get("37") == "351*7@4", f"enchantx: option 0 took 1 lapis ({d['button']['open'].get('37')})")
    run.check([int(x) for x in after.groups()] == [0, 0, 0], f"enchantx: the enchanted item has no offers any more ({after.groups()})")
    run.check("[ench]" not in text, "enchantx: the client logged no mismatch")


def check_anvilx(run, d, text):
    """The rework's anvil with the Rust client at 50 levels: the repair result appears, the take costs levels and diamonds, the client's own
    quote (`ench_ext::anvil::update` on the synced slots) never differed from the server's window property (MC_ENCH_DEBUG logs a difference)."""
    res = d["load"]["open"].get("2", "")
    run.check(res.startswith("278*1@") and int(res.split("@")[1]) < 700, f"anvilx: the repaired pickaxe is offered ({res})")
    lv0, lv1 = d["load"]["xp"][1], d["take"]["xp"][1]
    left = d["take"]["open"].get("1", "")
    used = 16 - (int(left.split("*")[1].split("@")[0]) if left else 0)
    run.check(lv0 == 50 and lv1 < lv0, f"anvilx: the take costs levels ({lv0} -> {lv1})")
    run.check(used > 0, f"anvilx: the take used {used} diamonds")
    got = [v for k, v in d["take"]["w0"].items() if v.startswith("278*1@")]
    run.check(len(got) == 1 and int(got[0].split("@")[1]) == int(res.split("@")[1]), f"anvilx: the repaired pickaxe is in the inventory ({got})")
    print(f"note    anvilx: pickaxe 700 -> {res.split('@')[1]} damage for {lv0 - lv1} levels and {used} diamonds")
    run.check("[ench]" not in text, "anvilx: the client's quote was the server's (no mismatch logged)")


EXTRA_CHECKS = {"enchantx": check_enchantx, "anvilx": check_anvilx}


# name -> (opener steps, gives, console lines (xp ...), groups, the kind the dump should show, second session check)
def scenarios(drops, ench=False):
    open_ = lambda block: [*M.at(block), "use", "untilopen", "wait:12"]
    gives_furnace = [(4, 64), (5, 16), (263, 8), (15, 8), (280, 40), (319, 4), (276, 1), (260, 5), (327, 1)]
    gives_brew = [(373, 3), (372, 8), (374, 4), (353, 8), (375, 4), (276, 1), (260, 5), (35, 10), (373, 1, 8193)]
    gives_ench = [(267, 1), (278, 1), (340, 3), (261, 1), (280, 10), (260, 5), (298, 1), (4, 32), (35, 10)]
    gives_anvil = [(267, 1), (267, 1, 100), (265, 6), (276, 1), (340, 1), (260, 5), (4, 32), (280, 10), (35, 10)]
    gives_beacon = [(265, 5), (264, 2), (388, 2), (266, 3), (4, 32), (260, 5), (276, 1), (280, 10), (35, 10)]
    gives_bench = [(5, 64), (17, 8), (280, 40), (4, 64), (35, 20), (35, 10, 14), (267, 1, 100), (267, 1, 200), (264, 2)]
    gives_trader = [(4, 64), (280, 40), (263, 16), (5, 16), (276, 1), (260, 5), (35, 20), (332, 16), (265, 10)]
    gives_player = [(298, 1), (299, 1), (309, 1), (86, 1), (310, 1), (5, 16), (276, 1), (280, 40), (4, 64)]
    plans = {
        "chest": (open_("chest"), STAND_ITEMS, [], plain_groups(27, drops), "Chest", not drops),
        "dchest": (open_("dchest"), STAND_ITEMS, [], plain_groups(54, drops), "Chest", not drops),
        "ender": (open_("ender"), STAND_ITEMS, [], plain_groups(27, False), "Chest", True),
        "dispenser": (open_("dispenser"), STAND_ITEMS, [], plain_groups(9, False), "Dispenser", True),
        "dropper": (open_("dropper"), STAND_ITEMS, [], plain_groups(9, False), "Dispenser", True),
        "hopper": (open_("hopper"), STAND_ITEMS, [], plain_groups(5, False), "Hopper", True),
        "furnace": (open_("furnace"), gives_furnace, [], furnace_groups(), "Furnace", True),
        "brewing": (open_("brewing"), gives_brew, [], brewing_groups(), "Brewing", True),
        "enchant": (open_("enchant"), gives_ench, ["xp 30L {name}"], enchant_groups(), "Enchant", True),
        "anvil": (open_("anvil"), gives_anvil, ["xp 40L {name}"], anvil_groups(), "Anvil", True),
        "beacon": (open_("beacon"), gives_beacon, [], beacon_groups(), "Beacon", True),
        "workbench": (open_("table"), gives_bench, [], workbench_groups(drops), "CraftingTable", not drops),
        "cartchest": (open_("cartchest"), STAND_ITEMS, [], plain_groups(27, False), "Chest", True),
        "carthopper": (open_("carthopper"), STAND_ITEMS, [], plain_groups(5, False), "Hopper", True),
        "trader": (["goto:villager", "wait:10", "use", "untilopen", "wait:15"], gives_trader, [], trader_groups(), "Trade", False),
        "player": (["inv", "wait:5"], gives_player, [], player_groups(), None, True),
        "armor": (["inv", "wait:5"], [(307, 1), (299, 1), (310, 1), (306, 1), (309, 1), (301, 1), (86, 1), (260, 5), (1, 8)], [], armor_groups(), None, True),
    }
    if ench:
        # (ENCH-6: the rework's table and anvil as the Rust client plays them: lapis in slot 37, the quote of ench_ext::anvil)
        plans["enchantx"] = (open_("enchant"), [(267, 1), (278, 1), (351, 8, 4), (260, 5), (280, 10), (4, 32), (35, 10), (5, 16), (298, 1)], ["xp 30L {name}"], enchantx_groups(), "Enchant", True)
        plans["anvilx"] = (open_("anvil"), [(278, 1, 700), (264, 16), (260, 5), (4, 32), (280, 10), (35, 10), (5, 16), (298, 1), (265, 4)], ["xp 50L {name}"], anvilx_groups(), "Anvil", True)
    return plans


def run_one(run, name, plan, transcript):
    opener, gives, cmds, groups, kind, second = plan
    pname = "Mc" + name.capitalize()
    steps = ["untilitem:44", "wait:10", *opener, "dump:open"]
    # after each group the client's own idea (`dump:LABEL`), then the server's (`resync` makes it send the whole window: `dump:LABELT`)
    for label, clicks in groups:
        steps += [*clicks, "wait:8", f"dump:{label}", "resync", "wait:8", f"dump:{label}T"]
    steps += ["esc", "wait:10", "dump:closed", "quit"]
    a = run.spawn(pname, "|".join([*M.arrive(), *steps]), f"{name}-a.log", env={"MC_ENCH_DEBUG": "1"})
    run.check(M.wait_login(run, pname), f"{pname}: the client is in")
    if not a.wait_for("step: look", 90) or "[client] DEAD" in a.text():
        raise M.Abort(f"{pname} did not reach the fixed spot alive (harness failure): " + a.text()[-400:])
    time.sleep(1.0)
    for c in cmds:
        run.server.proc.send(c.format(name=pname))
        time.sleep(0.5)
    for g in gives:
        run.server.proc.send(f"give {pname} " + " ".join(str(x) for x in g))
        time.sleep(0.5)
    text = run.finish(a, timeout=600)
    d = M.dumps(text)
    want = ["open", *[g + t for g, _ in groups for t in ("", "T")], "closed"]
    missing = [w for w in want if w not in d]
    run.check(not missing, f"{name}: the client printed all its dumps (missing {missing})")
    refused = re.findall(r"transaction (\d+) of window (\d+) refused", text)
    resyncs = len(re.findall(r"\[client\] resync: transaction", text))
    run.check(len(refused) <= resyncs,f"{name}: the server refused {len(refused) - resyncs} clicks besides the {resyncs} resyncs {refused[:8]}")
    # the client's idea of the state after a group against the server's: a difference is a click the client predicted wrongly (a mode 2
    # number key or a drag returns nothing the server could compare, so only a resync shows it)
    for g, _ in groups:
        if g in d and g + "T" in d:
            pred, truth = d[g], d[g + "T"]
            diffs = []
            for part in ("w0", "open", "cursor"):
                a, b = (M.steady(pred[part]) if part == "w0" else pred[part]), (M.steady(truth[part]) if part == "w0" else truth[part])
                if a != b:
                    if isinstance(a, dict):
                        diffs.append((part, [(k, a.get(k), b.get(k)) for k in sorted(set(a) | set(b), key=int) if a.get(k) != b.get(k)]))
                    else:
                        diffs.append((part, a, b))
            run.check(not diffs, f"{name}/{g}: the client's state is the server's after the group" + (f" - differs: {diffs}" if diffs else ""))
    if kind:
        run.check(d.get("open", {}).get("kind") == kind, f"{name}: the window is a {kind} window ({d.get('open', {}).get('kind')})")
    for w in ("[client] panic", "panicked", "not ported", "Not ported"):
        if w in text:
            run.check(False, f"{name}: the client printed {w!r}: " + text[text.index(w) - 200:text.index(w) + 300])
    tr = {}
    for k in want:
        if k in d:
            e = d[k]
            tr[k] = {"w0": M.steady(e["w0"]), "open": e["open"], "cursor": e["cursor"], "kind": e["kind"]}
    transcript[name] = tr
    if name in EXTRA_CHECKS:
        EXTRA_CHECKS[name](run, d, text)
    last = groups[-1][0] + "T"
    if second and d.get(last, {}).get("cursor"):
        # (the client's close empties its cursor, the server's close drops the stack, and the player who comes back picks it up again)
        print(f"note    {name}: the cursor holds {d[last]['cursor']} at the end: no second session")
        second = False
    if second and "closed" in d:
        again = M.second_session(run, pname, name)
        run.check(again is not None, f"{name}: the second session printed its dump")
        if again:
            same = M.steady(d["closed"]["w0"]) == M.steady(again["w0"])
            run.check(same, f"{name}: the client's inventory after the clicks is the server's")
            if not same:
                print("client:", M.steady(d["closed"]["w0"]))
                print("server:", M.steady(again["w0"]))


def compare(pa, pb):
    a, b = json.load(open(pa)), json.load(open(pb))
    bad = 0
    for name in sorted(set(a) | set(b)):
        if name not in a or name not in b:
            print(f"{name}: only in one of the runs")
            bad += 1
            continue
        for label in a[name]:
            if label not in b[name]:
                print(f"{name}/{label}: missing in B")
                bad += 1
                continue
            ea, eb = a[name][label], b[name][label]
            for part in ("w0", "open", "cursor"):
                if ea[part] != eb[part]:
                    bad += 1
                    if isinstance(ea[part], dict):
                        keys = sorted(set(ea[part]) | set(eb[part]), key=lambda s: int(s))
                        diff = [(k, ea[part].get(k), eb[part].get(k)) for k in keys if ea[part].get(k) != eb[part].get(k)]
                        print(f"{name}/{label}/{part}: A != B: {diff}")
                    else:
                        print(f"{name}/{label}/{part}: A {ea[part]!r} != B {eb[part]!r}")
    print("transcripts identical" if not bad else f"{bad} differences")
    return 1 if bad else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--drops", action="store_true", help="add the throw clicks (mode 4, outside) to chest / double chest / workbench; their dropped items are picked up later, so no second session there")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--tag", default="", help="suffix of the transcript file name")
    ap.add_argument("--compare", nargs=2, metavar=("A", "B"))
    ap.add_argument("--ench", action="store_true", help="the rust server with the enchanting rework on (`enchanting-rework=true`, ENCH-4/5): the scripted client is not ext-capable, so it plays as a vanilla client at the extended table / anvil")
    a = ap.parse_args()
    if a.ench:
        if a.server != "rust":
            print("--ench needs --server rust", file=sys.stderr)
            return 2
        import os
        os.environ["MCR_ENCH_REWORK"] = "1"
        a.tag = a.tag or "-ench"
    if a.compare:
        return compare(*a.compare)
    a.no_build = True if a.no_build else False
    run = M.Run(a)
    for f in (run.client, run.jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    plans = scenarios(a.drops, a.ench)
    names = a.only.split(",") if a.only else list(plans)
    for n in names:
        M.WORLD_OF[n] = "mp_containers"
    transcript = {}
    for n in names:
        print(f"--- {n} ({a.server} server)")
        before = len(run.results)
        run.begin(n)
        try:
            run_one(run, n, plans[n], transcript)
        except M.Abort as e:
            run.check(False, f"{n}: HARNESS ABORT: {e}")
        finally:
            tail = run.server.proc.text()[-2500:] if run.server else ""
            run.end()
        if any(not ok for ok, _ in run.results[before:]):
            print(f"\nserver log of {n} (tail):\n" + tail)
    out = ROOT / "run" / f"containers-{a.server}{a.tag}.json"
    json.dump(transcript, open(out, "w"), indent=1, sort_keys=True)
    print("transcript:", out)
    bad = [w for ok, w in run.results if not ok]
    print(f"\n{len(bad)} checks FAILED" if bad else f"container checks passed ({a.server} server)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
