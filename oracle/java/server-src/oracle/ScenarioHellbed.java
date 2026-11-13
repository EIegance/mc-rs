package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "hellbed" (suite worldhellbed: a superflat world whose biome is Hell, {@code 2;7,60x20;8}: bedrock under sixty layers of glass).
 * {@code BedBlock.use} in the overworld: {@code dimension.hasSpawnPoint() && world.getBiome(x, z) != Biome.HELL}; in this world the biome
 * IS Hell, so the bed explodes like one in the Nether (both halves removed, {@code world.explode(null, foot, 5.0F, true, true)}: power 5
 * with fire; the world is all glass, which no fire can burn on, so the blast's unseeded Random is never rolled). The creative player (from
 * tick 2) stands still; at 4 the cells around him are cleared (air over the glass) and two beds in a row set east of him (flags 2, metadata
 * 3 / 11: the head is the foot's eastern neighbour), at 6 he right-clicks the head of the first with an empty hand. Records
 * {@code bset i:tick i:x i:y i:z i:id i:meta i:flags}, {@code gamemode i:tick i:mode}. 30 ticks.
 */
final class ScenarioHellbed extends Scenario {
    boolean secondPlayer() {
        return false;
    }

    void bset(Ctx c, int x, int y, int z, int id, int meta, int flags) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, flags);
        c.lines.add("bset i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta + " i:" + flags);
    }

    int hx, hy, hz;

    void before(Ctx c) throws Exception {
        standStill(c);
        // (no drops: the foot of the clicked bed drops its item when the head goes, and the blast kills it; the Rust tracker does not announce
        // an item added that far from the origin before it is removed - a separate question from the bed's)
        if (c.i == 1) c.world.getGameRules().set("doTileDrops", "false");
        if (c.i == 2) {
            c.p.setGameMode(net.minecraft.world.WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:2 i:1");
        }
        if (c.i == 4) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            for (int x = px - 1; x <= px + 6; x++)
                for (int z = pz - 2; z <= pz + 2; z++) {
                    bset(c, x, py - 1, z, 20, 0, 2);
                    for (int y = py; y <= py + 3; y++) bset(c, x, y, z, 0, 0, 2);
                }
            bset(c, px + 2, py, pz, 26, 3, 2);
            bset(c, px + 3, py, pz, 26, 11, 2);
            bset(c, px + 4, py, pz, 26, 3, 2);
            bset(c, px + 5, py, pz, 26, 11, 2);
            hx = px + 3;
            hy = py;
            hz = pz;
        }
        if (c.i == 6) {
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(hx, hy, hz, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
        }
    }
}
