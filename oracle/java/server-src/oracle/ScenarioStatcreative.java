package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;
import net.minecraft.world.WorldSettings;

/**
 * Variant "statcreative" (A1 part 1, the statistics and achievements the server sends): the same events as {@code statkill} and a
 * craft in a creative player (game mode 1): a bow with no arrow in the inventory (the creative player needs none) shot at a
 * skeleton 57 blocks away ("snipeSkeleton", "killEnemy", mobs killed), a Sharpness 100 sword killing a zombie and a cow
 * (no wear; the used-item statistic still counts, "overkill"), a block dug (a creative player breaks it at once: no mined
 * statistic, no tool use), items dropped on the player (the pickup achievements), and a log crafted into planks in the player's
 * own 2x2 grid (the crafted statistic).
 */
final class ScenarioStatcreative extends Scenario {
    int px, py, pz;
    int skel = -1;
    int[] near;

    void nbt(Ctx c, int slot, ItemStack s) throws Exception {
        c.p.inventory.items[slot] = s;
        net.minecraft.nbt.NbtCompound t = new net.minecraft.nbt.NbtCompound();
        s.writeNbt(t);
        java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
        net.minecraft.nbt.NbtIo.write(t, new java.io.DataOutputStream(bo));
        c.lines.add("givenbt i:" + c.i + " i:" + slot + " " + ServerProbe.hex(bo.toByteArray()));
    }

    void click(Ctx c, int slot, int button, int mode) throws Exception {
        ItemStack expect = null;
        if ((mode == 0 || mode == 1) && slot >= 0 && slot < c.p.menu.slots.size()) {
            ItemStack cur = ((net.minecraft.inventory.slot.InventorySlot) c.p.menu.slots.get(slot)).getItem();
            expect = cur == null ? null : cur.copy();
        }
        PlayerProbe.queue(c.conn, c.lines, c.i, ScenarioEnchant.clickPacket(c.p.menu.networkId, slot, button, ++PlayerProbe.interaction, mode, expect));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) PotionUtil.pinItemRandom(c, 95L);
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 4, py, pz - 3, px + 62, py + 8, pz + 8, 0, 0);
            PotionUtil.fill(c, px - 4, py - 1, pz - 3, px + 62, py - 1, pz + 8, 1, 0);
            PotionUtil.fill(c, px + 54, py, pz - 1, px + 58, py + 2, pz - 1, 1, 0);
            PotionUtil.fill(c, px + 54, py, pz + 1, px + 58, py + 2, pz + 1, 1, 0);
            PotionUtil.fill(c, px + 58, py, pz, px + 58, py + 2, pz, 1, 0);
            PotionUtil.fill(c, px + 54, py + 3, pz - 1, px + 58, py + 3, pz + 1, 1, 0);
            c.p.setGameMode(WorldSettings.GameMode.byId(1));
            c.lines.add("gamemode i:" + c.i + " i:1");
        }
        if (i == 3) skel = D157.place(c, 51, px + 57.5, py, pz + 0.5, 90.0F).networkId;
        if (i == 6) {
            ItemStack bow = new ItemStack(261, 1, 0);
            bow.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[48], 100);
            nbt(c, 0, bow);
        }
        if (i == 8) {
            Entity e = entity(c, skel);
            double dx = e.x - c.p.x, dz = e.z - c.p.z;
            float yaw = (float) (Math.atan2(-dx, dz) * 180.0 / Math.PI);
            float pitch = (float) new ScenarioStatkill().solve(c, yaw, Math.sqrt(dx * dx + dz * dz), e.y + 0.9);
            c.lines.add("aim i:" + c.i + " f:" + Integer.toHexString(Float.floatToRawIntBits(yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(pitch)));
            ScenarioBow.look(c, yaw, pitch);
        }
        if (i == 10) ScenarioBow.useBow(c);
        if (i == 33) ScenarioBow.release(c);
        // the sword, a zombie and a cow next to the player
        if (i == 70) {
            ScenarioBow.look(c, 0.0F, 0.0F);
            ItemStack sword = new ItemStack(276, 1, 0);
            sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 100);
            nbt(c, 2, sword);
            selectSlot(c, 2);
        }
        if (i == 72) {
            near = new int[]{D157.place(c, 54, px + 0.5 + 1.4, py, pz + 0.5, 90.0F).networkId, D157.place(c, 92, px + 0.5, py, pz + 0.5 + 1.4, 0.0F).networkId};
        }
        if (i == 74) interact(c, near[0], 1);
        if (i == 78) interact(c, near[1], 1);
        // a block dug (the stone ahead: a creative player breaks it at once)
        if (i == 90) PotionUtil.fill(c, px + 1, py, pz + 3, px + 1, py, pz + 3, 1, 0);
        if (i == 92) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px + 1, py, pz + 3, 1));
        // items dropped on the player
        if (i == 100) {
            int[][] items = {{17, 1}, {334, 1}, {264, 1}, {369, 2}, {1, 1}};
            for (int k = 0; k < items.length; k++) {
                double x = c.p.x + 0.3 * (k - 2), z = c.p.z + 0.2;
                c.world.addEntity(new net.minecraft.entity.ItemEntity(c.world, x, c.p.y + 0.5, z, new ItemStack(items[k][0], items[k][1], 0)));
                c.lines.add("itemat i:" + c.i + " d:" + D157.d(x) + " d:" + D157.d(c.p.y + 0.5) + " d:" + D157.d(z) + " i:" + items[k][0] + " i:" + items[k][1] + " i:0");
            }
        }
        // a log into planks in the player's own grid
        if (i == 120) {
            PotionUtil.give(c, 5, 17, 2, 0);
            selectSlot(c, 5);
        }
        if (i == 122) click(c, 41, 0, 0);
        if (i == 124) click(c, 1, 1, 0);
        if (i == 126) click(c, 0, 0, 0);
        if (i == 128) click(c, 20, 0, 0);
    }
}
