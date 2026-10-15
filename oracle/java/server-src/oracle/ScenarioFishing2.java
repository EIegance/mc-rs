package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;

/**
 * The fishing bobber, part 2 (no animals, rain from 3): a flat stone stage with a pond of lava (11 x 11 x 3 from 5 blocks east).
 * The player casts into the lava (32): the bobber burns, the rain puts it out every tick (the fizz sound and its two draws),
 * sinks to the bottom and is reeled in (60, wear 0). A cast onto the stone (64) stays "in the ground" for 1200 ticks and the
 * bobber removes itself (the thrower's field is cleared: a new cast at 1280 casts again rather than reeling in), then the
 * player dies at 1290 ({@code damaged}) and the bobber is removed by its next tick. {@code Item.random} is pinned.
 * Records: {@code wfill i:tick x0 y0 z0 x1 y1 z1 id meta flags}, {@code give}, {@code wweather}, {@code damaged i:tick z:took},
 * {@code itemrandom l:seed}.
 */
final class ScenarioFishing2 extends Scenario {
    int px, py, pz;

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta + " i:2");
    }

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles a = new PlayerMovePacket.Angles();
        a.yaw = yaw;
        a.pitch = pitch;
        a.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, a);
    }

    void use(Ctx c) throws Exception {
        ItemStack s = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, s == null ? -1 : s.id, 1, s == null ? 0 : s.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.item.Item.class, "random");
                f.setAccessible(true);
                f.set(null, new java.util.Random(95)); // protected static in the original
            } catch (ReflectiveOperationException e) {
                throw new RuntimeException(e);
            }
            c.lines.add("itemrandom l:95");
        }
        if (i == 2) {
            px = net.minecraft.util.math.MathHelper.floor(c.p.x);
            py = net.minecraft.util.math.MathHelper.floor(c.p.y);
            pz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            fill(c, px - 6, py, pz - 14, px + 30, py + 10, pz + 14, 0, 0);
            fill(c, px - 6, py - 5, pz - 14, px + 30, py - 1, pz + 14, 1, 0);
            fill(c, px + 5, py - 3, pz - 5, px + 15, py - 1, pz + 5, 11, 0);
            c.p.inventory.items[0] = new ItemStack(346, 1, 0);
            c.lines.add("give i:2 i:0 i:346 i:1 i:0");
        }
        if (i == 3) {
            c.world.getData().setRaining(true);
            c.world.getData().setRainTime(100000);
            c.lines.add("wweather i:3 i:1 i:100000");
        }
        // into the lava, burning and put out by the rain, reeled in
        if (i == 30) look(c, -90.0F, 3.0F);
        if (i == 32) use(c);
        if (i == 60) use(c);
        // onto the stone: 1200 ticks, then the bobber removes itself
        if (i == 62) look(c, -90.0F, 25.0F);
        if (i == 64) use(c);
        // a cast again (nothing to reel in), then the player dies
        if (i == 1280) use(c);
        if (i == 1290) {
            boolean took = c.p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
            c.lines.add("damaged i:" + c.i + " z:" + (took ? 1 : 0));
        }
    }
}
