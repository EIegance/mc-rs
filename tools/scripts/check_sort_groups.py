#!/usr/bin/env python3
"""Validate docs/extensions/inventory-sorting/groups.csv against the port's item registries.

Checks (stdlib only; run as `python -I tools/scripts/check_sort_groups.py`):
  - the header is exactly id,meta,name,group,subgroup,order_in_group,notes;
  - every id of crates/mc-core/src/item_display_names.rs (the 333 registered Item.BY_ID entries, cross-checked
    against item_table.rs) has at least one row, and no row names an unregistered id;
  - (id, meta) pairs are unique; '*' never mixes with explicit metas of the same id;
  - metas of a name-varying id (a `Names::Sub` entry, 16 metas) are exactly its distinct-name metas: meta 0 and every
    meta whose name is new (a later meta repeating an earlier name is an alias, not a variant);
  - ids whose registry name is one for all metas use '*', except the explicit variants listed in SPECIAL_VARIANTS;
  - potion (373) rows: 6 bases + 52 creative potions, each meta in 0..32767; spawn eggs (383): the 24 spawn-egg
    entity ids (SPAWN_EGG_IDS, all present in the port's entity_key table);
  - order_in_group is 1..n without gaps per group; names and subgroups are non-empty;
  - the groups in the CSV are exactly the numbered groups of groups.md, in the same order.
Exit status 0 when everything passes; prints `SORT GROUPS OK ...` as the last line.
"""
import csv
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_sort_groups  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
CSV_PATH = ROOT / "docs/extensions/inventory-sorting/groups.csv"
MD_PATH = ROOT / "docs/extensions/inventory-sorting/groups.md"
NAMES_RS = ROOT / "crates/mc-core/src/item_display_names.rs"
ITEMS_RS = ROOT / "crates/mc-core/src/item_table.rs"
LANG_RS = ROOT / "crates/mc-core/src/lang_names.rs"

HEADER = ["id", "meta", "name", "group", "subgroup", "order_in_group", "notes"]
# name-varying ids that are NOT Names::Sub in the registry: explicit metas, with the reason
SPECIAL_VARIANTS = {
    322: {0, 1},  # golden apple: one name for both metas (meta 1 = enchanted golden apple)
}
POTION_ID = 373
POTION_ROWS = 6 + 52  # PotionItem.addToCreativeMenu's distinct effect lists + the six base metas
SPAWN_EGG_ID = 383
SPAWN_EGG_IDS = {50, 51, 52, 54, 55, 56, 57, 58, 59, 60, 61, 62, 65, 66, 90, 91, 92, 93, 94, 95, 96, 98, 100, 120}


def read_registry():
    names_src = NAMES_RS.read_text(encoding="utf8")
    entries = re.findall(r'\((\d+), Names::(One|Sub)\((.*?)\)\),\n', names_src)
    names = {}
    for ident, kind, body in entries:
        ident = int(ident)
        if kind == "One":
            names[ident] = ("One", [re.search(r'"(.*)"', body).group(1)])
        else:
            names[ident] = ("Sub", re.findall(r'"([^"]*)"', body))
    items_src = ITEMS_RS.read_text(encoding="utf8")
    items = {
        int(i): custom == "true"
        for i, custom in re.findall(r'id: (\d+), max_stack_size: \d+, max_damage: \d+, has_custom_data: (true|false)', items_src)
    }
    if set(items) != set(names):
        raise SystemExit(f"registry mismatch: item_table.rs vs item_display_names.rs: {set(items) ^ set(names)}")
    return names, items


def valid_sub_metas(name_list):
    """Metas whose name is new: meta 0, and every meta whose name differs from all earlier metas' names."""
    seen = set()
    out = set()
    for meta, name in enumerate(name_list):
        if meta == 0 or name not in seen:
            out.add(meta)
        seen.add(name)
    return out


def main():
    errors = []
    names, custom = read_registry()

    with CSV_PATH.open(encoding="utf8", newline="") as f:
        reader = csv.reader(f)
        header = next(reader)
        rows = list(reader)
    if header != HEADER:
        errors.append(f"header is {header}, expected {HEADER}")

    entity_src = LANG_RS.read_text(encoding="utf8")
    entity_fn = entity_src[entity_src.index("pub fn entity_key"):]
    entity_ids = {int(i) for i in re.findall(r"(\d+) => \"", entity_fn)}

    by_id = {}
    by_group = {}
    seen_pairs = set()
    parsed = []
    for lineno, row in enumerate(rows, start=2):
        if len(row) != len(HEADER):
            errors.append(f"line {lineno}: {len(row)} columns")
            continue
        rec = dict(zip(HEADER, row))
        try:
            ident = int(rec["id"])
            order = int(rec["order_in_group"])
        except ValueError:
            errors.append(f"line {lineno}: id/order_in_group not an integer")
            continue
        meta = rec["meta"]
        if meta != "*":
            try:
                meta = int(meta)
            except ValueError:
                errors.append(f"line {lineno}: meta {rec['meta']!r} is neither '*' nor an integer")
                continue
        if not rec["name"].strip():
            errors.append(f"line {lineno}: empty name")
        if not rec["group"].strip() or not rec["subgroup"].strip():
            errors.append(f"line {lineno}: empty group or subgroup")
        if (ident, meta) in seen_pairs:
            errors.append(f"line {lineno}: duplicate id/meta {ident}/{meta}")
        seen_pairs.add((ident, meta))
        by_id.setdefault(ident, []).append(meta)
        by_group.setdefault(rec["group"], []).append(order)
        parsed.append((ident, meta, rec))

    for ident, metas in sorted(by_id.items()):
        explicit = [m for m in metas if m != "*"]
        if "*" in metas and explicit:
            errors.append(f"id {ident}: '*' mixed with explicit metas {sorted(explicit)}")

    for ident in sorted(set(names) | set(by_id)):
        if ident not in names:
            errors.append(f"id {ident} in CSV but not in the item registry")
            continue
        if ident not in by_id:
            errors.append(f"id {ident} ({names[ident][1][0]}) is missing from the CSV")
            continue
        metas = by_id[ident]
        explicit = {m for m in metas if m != "*"}
        kind, name_list = names[ident]
        if kind == "Sub":
            if "*" in metas:
                errors.append(f"id {ident}: name varies by meta, '*' is not allowed")
                continue
            want = valid_sub_metas(name_list)
            if explicit != want:
                errors.append(f"id {ident}: metas {sorted(explicit)} != registry variants {sorted(want)}")
        elif ident == POTION_ID:
            if "*" in metas or not all(isinstance(m, int) and 0 <= m <= 32767 for m in metas):
                errors.append("potion 373: metas must be explicit integers in 0..32767")
            if len(metas) != POTION_ROWS:
                errors.append(f"potion 373: {len(metas)} rows, expected {POTION_ROWS}")
        elif ident == SPAWN_EGG_ID:
            if explicit != SPAWN_EGG_IDS or not SPAWN_EGG_IDS <= entity_ids:
                errors.append(f"spawn eggs 383: metas {sorted(explicit)} != egg entity ids {sorted(SPAWN_EGG_IDS)}")
        elif ident in SPECIAL_VARIANTS:
            if explicit != SPECIAL_VARIANTS[ident]:
                errors.append(f"id {ident}: metas {sorted(explicit)} != {sorted(SPECIAL_VARIANTS[ident])}")
        else:
            if explicit:
                errors.append(f"id {ident}: one name for all metas but explicit metas {sorted(explicit)} given")

    for group, orders in by_group.items():
        if sorted(orders) != list(range(1, len(orders) + 1)):
            errors.append(f"group {group!r}: order_in_group is not 1..{len(orders)}")

    md = MD_PATH.read_text(encoding="utf8") if MD_PATH.exists() else ""
    md_groups = re.findall(r"^\d+\. `([^`]+)`", md, re.M)
    csv_groups = list(dict.fromkeys(rec["group"] for _, _, rec in parsed))
    if md_groups != csv_groups:
        errors.append(f"groups.md list {md_groups} != CSV groups {csv_groups}")

    table = gen_sort_groups.OUT.read_text(encoding="utf8").replace("\r\n", "\n") if gen_sort_groups.OUT.exists() else ""
    if table != gen_sort_groups.generate():
        errors.append("crates/mc-core/src/inv_sort/groups_table.rs is missing or stale: run python -I tools/scripts/gen_sort_groups.py")

    if errors:
        for e in errors:
            print("ERROR:", e)
        print(f"SORT GROUPS FAILED: {len(errors)} problem(s)")
        return 1
    print(f"groups: {len(csv_groups)}; rows: {len(parsed)}; registry ids: {len(names)}")
    for g in csv_groups:
        print(f"  {len(by_group[g]):4d}  {g}")
    print(f"SORT GROUPS OK: {len(parsed)} rows cover {len(names)} registry ids, {len(csv_groups)} groups")
    return 0


if __name__ == "__main__":
    sys.exit(main())
