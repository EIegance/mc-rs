package oracle;

/**
 * Variant "leaves" of the player suites (suites worldleaves*): a player at spawn, as runTicks' "player" variant, with
 * the item entities recorded. LeavesBlock.tick breaks a leaf that has the check-decay bit (meta & 8), no bit 4, and
 * no log within its decay region, and dropItems spawns the apple / sapling there. The probe only calls ServerWorld.tick
 * (entities are not ticked), so an item stays where it was spawned.
 *
 * Velocities and yaw are left out: ItemEntity's constructor draws them from Math.random(), which is not seeded before
 * the probe's reset (the items already in the world at tick 0 come from generation). Positions, stacks and timers are
 * recorded.
 *
 *   leafitem i:<tick> i:<item entities> l:<hash>           after every tick: the count and a hash of their state
 *   leafitems i:<n> d:<x> d:<y> d:<z> i:<id> i:<size> i:<damage> i:<pickUpDelay> i:<age>
 *                                                          at tick 0 (before the first tick) and after the last tick,
 *                                                          in world.entities order
 *
 * The hash is h = 31 * h + bits(value) over x, y, z, id, size, damage, pickUpDelay, age, with Java long arithmetic
 * (wrapping); the double bits are the raw bits of the value.
 */
final class ScenarioLeaves {
    private ScenarioLeaves() {
    }

    static String tickLine(net.minecraft.server.world.ServerWorld world, int tick) {
        int n = 0;
        long h = 0;
        for (Object o : world.entities) {
            if (!(o instanceof net.minecraft.entity.ItemEntity)) continue;
            net.minecraft.entity.ItemEntity it = (net.minecraft.entity.ItemEntity) o;
            n++;
            net.minecraft.item.ItemStack st = it.getItem();
            h = h * 31 + Double.doubleToRawLongBits(it.x);
            h = h * 31 + Double.doubleToRawLongBits(it.y);
            h = h * 31 + Double.doubleToRawLongBits(it.z);
            h = h * 31 + st.id;
            h = h * 31 + st.size;
            h = h * 31 + st.getDamage();
            h = h * 31 + it.pickUpDelay;
            h = h * 31 + it.age;
        }
        return "leafitem i:" + tick + " i:" + n + " l:" + h;
    }

    static java.util.List<String> itemLines(net.minecraft.server.world.ServerWorld world) {
        java.util.List<String> out = new java.util.ArrayList<String>();
        int n = 0;
        for (Object o : world.entities) {
            if (!(o instanceof net.minecraft.entity.ItemEntity)) continue;
            net.minecraft.entity.ItemEntity it = (net.minecraft.entity.ItemEntity) o;
            net.minecraft.item.ItemStack st = it.getItem();
            out.add("leafitems i:" + n + " d:" + Long.toHexString(Double.doubleToRawLongBits(it.x))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(it.y))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(it.z))
                    + " i:" + st.id + " i:" + st.size + " i:" + st.getDamage() + " i:" + it.pickUpDelay + " i:" + it.age);
            n++;
        }
        return out;
    }
}
