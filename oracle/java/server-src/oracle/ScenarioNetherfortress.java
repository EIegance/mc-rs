package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "netherfortress" (D158): natural monster spawning in the Nether next to a fortress (world seed 49: a fortress of 149
 * pieces starts at chunk 4, 5; the portal's far side is within its reach). After the arrival the client walks three blocks from
 * the portal, 30 ticks after it a box of glass is made around him (nothing can see him through it: no fireball, no arrow, no
 * burst) and mob spawning is switched on. For the rest of the run the spawner picks its entries: inside the fortress (a piece
 * holds the position, or the nether bricks under it in the first start's box) blazes, zombie pigmen, skeletons (wither
 * skeletons four times in five) and magma cubes, elsewhere ghasts, pigmen and magma cubes. The spawner's chunk map is recorded
 * with its identity hashes ({@code nspawnorder}, the Nether's, after each tick).
 */
final class ScenarioNetherfortress extends ScenarioNether {
    ScenarioNetherfortress() {
        recordSpawnOrder = true;
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y), bz = MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by + 4, bz + 2, 20);
            nfill(c, bx - 1, by, bz - 1, bx + 1, by + 3, bz + 1, 0);
            mobSpawning(c, true);
        }
    }
}
