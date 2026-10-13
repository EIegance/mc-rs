package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "useitems" (D165): the player's own use of the items the dispensers fire. Spawn eggs on the floor of the open
 * ground (pig, sheep, cow, chicken, horse, wolf, mooshroom, villager, an egg with no mob, a fence's top) and on the floor
 * of a closed stone room (creeper, zombie, skeleton, spider, slime, zombie pigman, magma cube, enderman, blaze); eggs on
 * water (the player looks at the pool); experience bottles thrown in the air; firework rockets on a block (with a tag,
 * without); fire charges on a block's top and sides. The stage is built at tick 2 ({@code wfill}); the held stacks are
 * recorded as {@code give} / {@code givenbt}; the static {@code Item.random} is pinned.
 */
final class ScenarioUseitems extends Scenario {
    int px, py, pz;
    final java.util.Set<Integer> horsesSeen = new java.util.HashSet<Integer>();

    /** {tick, item, meta, block dx, dy, dz, face, hit x16, y16, z16} of a use on a block. */
    final List<int[]> uses = new ArrayList<int[]>();

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        PotionUtil.fill(c, x0, y0, z0, x1, y1, z1, id, 0);
    }

    void onBlock(int tick, int item, int meta, int dx, int dy, int dz, int face) {
        int hx = 8, hy = 8, hz = 8;
        if (face == 1) hy = 16;
        if (face == 2) hz = 0;
        if (face == 4) hx = 0;
        uses.add(new int[]{tick, item, meta, dx, dy, dz, face, hx, hy, hz});
    }

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void build(Ctx c) throws Exception {
        px = MathHelper.floor(c.p.x);
        py = MathHelper.floor(c.p.y);
        pz = MathHelper.floor(c.p.z);
        fill(c, px - 8, py, pz + 1, px + 8, py + 6, pz + 12, 0);
        fill(c, px - 8, py - 1, pz + 1, px + 8, py - 1, pz + 12, 1);
        // a closed room (3 x 3 x 3 inside, stone around) east of the player
        fill(c, px + 3, py - 1, pz + 3, px + 7, py + 3, pz + 7, 1);
        fill(c, px + 4, py, pz + 4, px + 6, py + 2, pz + 6, 0);
        // a pool in front (stone ring, water inside), a fence, a stone block to light fires against
        fill(c, px - 3, py - 1, pz + 2, px, py - 1, pz + 5, 1);
        fill(c, px - 2, py - 1, pz + 3, px - 1, py - 1, pz + 4, 9);
        fill(c, px - 5, py, pz + 2, px - 5, py, pz + 2, 85);
        fill(c, px + 2, py, pz + 2, px + 2, py, pz + 2, 1);
        PotionUtil.pinItemRandom(c, 165);
        // open ground: animals along z + 6 / z + 7
        int[] open = {90, 91, 92, 93, 100, 95, 96, 120, 53, 200};
        for (int k = 0; k < open.length; k++) {
            if (k < 8) onBlock(6 + 3 * k, 383, open[k], -5 + k, -1, 6, 1);
            else onBlock(6 + 3 * k, 383, open[k], -3 + (k - 8), -1, 7, 1);
        }
        // on a fence's top
        onBlock(38, 383, 90, -5, 0, 2, 1);
        // the closed room's floor (inside: x + 4 .. 6, z + 4 .. 6)
        int[] caged = {50, 54, 51, 52, 55, 57, 62, 58, 61};
        for (int k = 0; k < caged.length; k++) onBlock(44 + 3 * k, 383, caged[k], 4 + k % 3, -1, 4 + (k / 3) % 3, 1);
        // fireworks (with a tag, without), fire charges
        onBlock(80, 401, 0, -1, -1, 1, 1);
        onBlock(84, 401, 0, 0, -1, 1, 1);
        onBlock(88, 385, 0, 2, -1, 1, 1);
        onBlock(90, 385, 0, 2, 0, 2, 2);
        onBlock(92, 385, 0, 2, 0, 2, 4);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 2) build(c);
        if (i < 3) return;
        ScenarioDispense.recordHorses(c, horsesSeen);
        for (int[] u : uses) {
            if (u[0] != i) continue;
            if (u[1] == 401 && u[0] == 80) nbt(c, 0, ScenarioDispense.fireworks(1));
            else PotionUtil.give(c, 0, u[1], u[1] == 401 ? 2 : 1, u[2]);
            ItemStack s = c.p.inventory.items[0];
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(px + u[3], py + u[4], pz + u[5], u[6], u[1], s.size, u[2], u[7] / 16.0F, u[8] / 16.0F, u[9] / 16.0F));
        }
        // eggs on water: the player looks at the pool
        if (i == 99) ScenarioBuckets.aimAt(c, px - 1.0, py - 0.5, pz + 4.0);
        if (i == 100) {
            PotionUtil.give(c, 0, 383, 2, 94);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 383, 2, 94, 0.0F, 0.0F, 0.0F));
        }
        if (i == 103) {
            PotionUtil.give(c, 0, 383, 1, 90);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 383, 1, 90, 0.0F, 0.0F, 0.0F));
        }
        // an egg with no mob on water (kept); a pool-side look at the floor (no water: nothing)
        if (i == 106) {
            PotionUtil.give(c, 0, 383, 1, 200);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 383, 1, 200, 0.0F, 0.0F, 0.0F));
        }
        // experience bottles thrown upwards
        if (i == 109) ScenarioBow.look(c, 0.0F, -25.0F);
        if (i == 110 || i == 116 || i == 122) {
            PotionUtil.give(c, 0, 384, 3, 0);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 384, 3, 0, 0.0F, 0.0F, 0.0F));
        }
        if (i == 125) {
            PotionUtil.give(c, 0, 401, 1, 0);
            PlayerProbe.queue(c.conn, c.lines, i, PlayerProbe.use(-1, 255, -1, 255, 401, 1, 0, 0.0F, 0.0F, 0.0F));
        }
    }
}
