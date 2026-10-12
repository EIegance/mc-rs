"""Translate the FortressPieces postProcess bodies with j2r (porting aid; output is reviewed and oracle-verified).

Usage: python -I tools/scripts/gen_fortress.py > out.rs   (prints one Rust method per piece class)
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import j2r  # noqa: E402

SRC = (j2r.REF / "world" / "gen" / "structure" / "FortressPieces.java").read_text(encoding="utf-8")

CLASSES = ["BlazeSpawner", "BridgeCrossing", "BridgeEnd", "BridgeStairs", "CastleEntrance", "CorridorBalcony", "LargeCrossing",
           "NetherwartFarm", "SmallCorridor", "SmallCorridorCrossing", "SmallCorridorLeftTurn", "SmallCorridorRightTurn",
           "StairsCorridor", "StraightBridge"]

METHODS = {
    "fillWithOutline": ("b.fill_outline(world, clip, {2}, {3}, {4}, {5}, {6}, {7}, {8}, {9}, {10})", "void",
                        [None, None, "i32", "i32", "i32", "i32", "i32", "i32", "i32", "i32", None]),
    "setBlockWithMetadata": ("b.set(world, {1}, {2}, {3}, {4}, {5}, clip)", "void", [None, "i32", "i32", "i32", "i32", "i32", None]),
    "fillColumnDown": ("super::temple::fill_column_down(b, world, {1}, {2}, {3}, {4}, {5}, clip)", "void",
                       [None, "i32", "i32", "i32", "i32", "i32", None]),
    "postProcessBlockMetadata": ("b.post_process_meta({0}, {1})", "i32", ["i32", "i32"]),
    "transformX": ("b.transform_x({0}, {1})", "i32", ["i32", "i32"]),
    "transformY": ("b.transform_y({0})", "i32", ["i32"]),
    "transformZ": ("b.transform_z({0}, {1})", "i32", ["i32", "i32"]),
    "placeChestWithLoot": ("b.place_chest(world, clip, random, {3}, {4}, {5}, &loot(), {7})", "bool",
                           [None, None, None, "i32", "i32", "i32", None, "i32"]),
}

FIELDS = {
    "hasChest": ("self.has_chest", "bool"),
    "hasLootChest": ("self.has_chest", "bool"),
    "shouldGenerateMobSpawner": ("self.has_spawner", "bool"),
    "seed": ("self.seed", "i32"),
}


def main():
    for cls in CLASSES:
        body = j2r.method_body(SRC, cls, "postProcess")
        ctx = j2r.Ctx(fields=FIELDS, methods=METHODS, base="b", plain=True,
                      locals_={"world": ("world", "world"), "random": ("random", "random"), "bounds": ("clip", "box")})
        try:
            rust = j2r.translate_block(body, ctx, indent=2)
        except j2r.Untranslatable as e:
            rust = f"        todo!(\"untranslatable: {e}\")"
        name = j2r.snake(cls)
        print(f"    /// `{cls}.postProcess`.")
        print(f"    fn post_process_{name}(&mut self, b: &PieceBase, world: &mut World, random: &JavaRandom, clip: &StructureBox) -> bool {{")
        print(rust)
        print("    }\n")


if __name__ == "__main__":
    main()
