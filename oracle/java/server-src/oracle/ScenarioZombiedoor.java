package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "zombiedoor" (D168): zombies break a wooden door on hard difficulty ({@code BreakDoorGoal}, difficulty 3). The
 * dusk of "zombievil" (the zombies do not burn). A stone platform (cleared above) is built beside the player at 2; three
 * zombies ({@code mobat}, at 3) stand five and a half blocks south of the player in the open, see the player and walk to him ({@code
 * TrackTargetGoal}). At 6 (the zombies are still walking to him, 4 blocks from the door) the player is shut in a stone room (interior 5 x 4, roof, a wooden door and an iron door in
 * its south wall; the zombies have sight of it only through the doors' gap, so they lose sight and walk to the doors
 * with the target they have): the zombies path to the wooden door (the iron door is not passable for them), knock
 * (world event 1010, one tick in twenty) and break it (240 ticks; world events 1012 and 2001, the door becomes air on
 * hard), then walk in. Resistance V on the player (no damage, everything else happens). 400 ticks.
 */
final class ScenarioZombiedoor extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(12600L);
            c.world.difficulty = 3;
            c.lines.add("hdiff i:1 i:3");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the platform and the air above it
            fill(c, px - 6, py, pz - 7, px + 6, py + 4, pz + 7, 0, 0);
            fill(c, px - 6, py - 1, pz - 7, px + 6, py - 1, pz + 7, 1, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
        }
        if (c.i == 3) {
            D157.place(c, 54, px - 0.5, py, pz + 5.5, 0.0F);
            D157.place(c, 54, px - 2.5, py, pz + 5.5, 0.0F);
            D157.place(c, 54, px + 1.5, py, pz + 5.5, 0.0F);
        }
        if (c.i == 6) {
            // the room round the player: walls x -3..3, z -3..2, roof at 3; the south wall has a wooden door at x -1 and an iron door at x 1
            fill(c, px - 3, py, pz - 3, px - 3, py + 2, pz + 2, 1, 0);
            fill(c, px + 3, py, pz - 3, px + 3, py + 2, pz + 2, 1, 0);
            fill(c, px - 3, py, pz - 3, px + 3, py + 2, pz - 3, 1, 0);
            fill(c, px - 3, py, pz + 2, px + 3, py + 2, pz + 2, 1, 0);
            fill(c, px - 3, py + 3, pz - 3, px + 3, py + 3, pz + 2, 1, 0);
            fill(c, px - 1, py, pz + 2, px - 1, py, pz + 2, 64, 1);
            fill(c, px - 1, py + 1, pz + 2, px - 1, py + 1, pz + 2, 64, 8);
            fill(c, px + 1, py, pz + 2, px + 1, py, pz + 2, 71, 1);
            fill(c, px + 1, py + 1, pz + 2, px + 1, py + 1, pz + 2, 71, 8);
        }
    }
}
