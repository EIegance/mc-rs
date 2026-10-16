package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sounds" (P23): the sounds the server sends for a player's actions. A flat stone stage (x -6..+8, z -6..+10 around the
 * player) with a lava pool (x +3..+5, z -3..-1, on the floor level) and a stone wall on the west (x -4, z +1..+8, y -1..+3).
 * <ul>
 * <li>2: the stage ({@code wfill} records: all set with flags 2);</li>
 * <li>10, 14: a right-click on the lever on the wall (off, then on: {@code random.click} 0.3 at 0.5, then 0.6);</li>
 * <li>20: a stone item dropped into the lava pool ({@code titem}): its lava fizz ({@code random.fizz} 0.4, 2.0 + r * 0.4) every
 * 25 ticks or when it moves;</li>
 * <li>24: a right-click on the stone button on the wall (pressed: {@code random.click} 0.3 at 0.6), released 20 ticks later (0.5);</li>
 * <li>40: a right-click on the wooden button (pressed at 0.6, released 30 ticks later at 0.5);</li>
 * <li>60: an experience orb ({@code xporb}) at the player's feet: its pickup sound (random.orb 0.1, its own pitch);</li>
 * <li>80: fire on the floor (a {@code wfill} of fire at x +1, y 0, z +4), punched out from the stone beside it (a start of mining with
 * the bare hand, the face up): {@code extinguishFire} sends world event 1004 ({@code random.fizz} 0.5, 2.6 + r * 0.8).</li>
 * </ul>
 * The records are {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}, {@code titem i:tick d:x d:y d:z i:id i:count i:damage} and
 * {@code xporb i:tick d:x d:y d:z i:xp}. 120 ticks.
 */
final class ScenarioSounds extends Scenario {
    int px, py, pz;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }

    /** A right-click on a block face with the hand (the item the client holds: none). */
    void click(Ctx c, int x, int y, int z, int face) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(x, y, z, face, held == null ? -1 : held.id, held == null ? 0 : held.size, 0, 0.5F, 0.5F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        int i = c.i;
        standStill(c);
        if (i == 1) PotionUtil.pinItemRandom(c, 223);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 6, py, pz - 6, px + 8, py + 4, pz + 10, 0, 0);
            fill(c, px - 6, py - 1, pz - 6, px + 8, py - 1, pz + 10, 1, 0);
            fill(c, px + 3, py - 1, pz - 3, px + 5, py - 1, pz - 1, 11, 0);
            fill(c, px - 4, py - 1, pz + 1, px - 4, py + 3, pz + 8, 1, 0);
            fill(c, px - 3, py, pz + 2, px - 3, py, pz + 2, 69, 1);
            fill(c, px - 3, py + 1, pz + 4, px - 3, py + 1, pz + 4, 77, 1);
            fill(c, px - 3, py + 1, pz + 6, px - 3, py + 1, pz + 6, 143, 1);
        }
        if (i == 10 || i == 14) click(c, px - 3, py, pz + 2, 5);
        if (i == 20) {
            c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, px + 4.5, py + 2.0, pz - 2.5, new ItemStack(1, 1, 0)));
            c.lines.add("titem i:" + i + " d:" + d(px + 4.5) + " d:" + d(py + 2.0) + " d:" + d(pz - 2.5) + " i:1 i:1 i:0");
        }
        if (i == 24) click(c, px - 3, py + 1, pz + 4, 5);
        if (i == 40) click(c, px - 3, py + 1, pz + 6, 5);
        if (i == 60) {
            net.minecraft.entity.ExperienceOrbEntity orb = new net.minecraft.entity.ExperienceOrbEntity(c.world, px + 0.5, py + 1.0, pz + 0.5, 3);
            c.world.addEntity(orb);
            c.lines.add("xporb i:" + i + " d:" + d(px + 0.5) + " d:" + d(py + 1.0) + " d:" + d(pz + 0.5) + " i:3");
        }
        if (i == 80) {
            fill(c, px + 1, py, pz + 4, px + 1, py, pz + 4, 51, 0);
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px + 1, py - 1, pz + 4, 1));
        }
    }
}
