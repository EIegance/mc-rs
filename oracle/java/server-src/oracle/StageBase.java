package oracle;

import net.minecraft.item.ItemStack;

/**
 * The shared part of the D187 stage scenarios (blockuse2, mineodd, enchmine): a stage the probe builds at tick 2
 * (each block set is recorded as {@code put}/{@code fill}, the stacks as {@code give}), then a schedule of right-clicks
 * and hand actions. Not a variant of its own (no suite names it).
 *
 * <p>Records: {@code put i:x i:y i:z i:id i:meta}, {@code fill i:x0 i:y0 i:z0 i:x1 i:y1 i:z1 i:id},
 * {@code give i:tick i:slot i:id i:count i:damage i:n (i:enchId i:level){n}}, {@code food i:tick i:level},
 * {@code armor i:tick i:slot i:id i:n (i:enchId i:level){n}}. The Rust test replays them in the same order.
 */
abstract class StageBase extends Scenario {
    int px, py, pz;
    /** {tick, action, x, y, z, face}: action -1 selects the hotbar slot x, -2 right-clicks (x y z face) with the held stack. */
    final java.util.List<int[]> plan = new java.util.ArrayList<int[]>();

    void put(Ctx c, int x, int y, int z, int id, int meta) {
        c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("put i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:" + meta);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("fill i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    /** A stack in a hotbar slot, with enchantments {id, level, ...}. */
    void give(Ctx c, int slot, int id, int count, int damage, int... ench) {
        ItemStack s = new ItemStack(id, count, damage);
        StringBuilder sb = new StringBuilder("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:" + damage + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        c.p.inventory.items[slot] = s;
        c.lines.add(sb.toString());
    }

    void setFood(Ctx c, int level) throws Exception {
        java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        fl.setAccessible(true);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        fl.setInt(hm.get(c.p), level);
        c.lines.add("food i:" + c.i + " i:" + level);
    }

    /** A worn armour piece (slot 0 boots .. 3 helmet) with enchantments. */
    void armor(Ctx c, int slot, int id, int... ench) {
        ItemStack s = new ItemStack(id, 1, 0);
        StringBuilder sb = new StringBuilder("armor i:" + c.i + " i:" + slot + " i:" + id + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        c.p.inventory.armor[slot] = s;
        c.lines.add(sb.toString());
    }

    void at(int tick, int action, int x, int y, int z) {
        plan.add(new int[]{tick, action, x, y, z, 1});
    }

    /** A start at {@code start} and, when {@code finish} > 0, a finish at {@code finish} (an instant block: 0). */
    void mine(int start, int finish, int x, int y, int z) {
        at(start, 0, x, y, z);
        if (finish > 0) at(finish, 2, x, y, z);
    }

    void select(int tick, int slot) {
        plan.add(new int[]{tick, -1, slot, 0, 0, 0});
    }

    /** The client closing window {@code id}. */
    void close(int tick, int id) {
        plan.add(new int[]{tick, -3, id, 0, 0, 0});
    }

    /** The client turning to {@code yaw} degrees (a position-and-look packet at the player's position). */
    void yaw(int tick, float yaw) {
        plan.add(new int[]{tick, -4, Float.floatToRawIntBits(yaw), 0, 0, 0});
    }

    void click(int tick, int x, int y, int z, int face) {
        plan.add(new int[]{tick, -2, x, y, z, face});
    }

    /** Runs the schedule entries of this tick. */
    void runPlan(Ctx c) throws Exception {
        for (int[] e : plan) {
            if (e[0] != c.i) continue;
            if (e[1] == -1) {
                selectSlot(c, e[2]);
            } else if (e[1] == -4) {
                PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, Float.intBitsToFloat(e[2]), c.p.pitch, true));
            } else if (e[1] == -3) {
                PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(e[2]));
            } else if (e[1] == -2) {
                ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
                PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(e[2], e[3], e[4], e[5], held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.5F));
            } else {
                PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(e[1], e[2], e[3], e[4], e[5]));
            }
        }
    }

    /** A cleared stage px-3..px+3 by pz+1..pz+4 (air up to py+3), a stone floor and a stone wall at pz+5. */
    void clearStage(Ctx c) {
        fill(c, px - 3, py, pz + 1, px + 3, py + 3, pz + 4, 0);
        fill(c, px - 3, py - 1, pz + 1, px + 3, py - 1, pz + 4, 1);
        fill(c, px - 3, py, pz + 5, px + 3, py + 3, pz + 5, 1);
    }
}
