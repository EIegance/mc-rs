package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "eggnamed" (D196): spawn eggs with a display name ({@code SpawnEggItem.useOn} / {@code startUsing}:
 * {@code hasCustomHoverName} then {@code setCustomName(getHoverName())} after the mob is added). At 5 the player gets a pig egg
 * named "Porky", a cow egg named with the empty string, an unnamed sheep egg, a chicken egg named "Chick" and a cow egg named
 * "Water". From 8 he uses slots 0 to 3 on the floor of a stone stage (the mobs appear with or without a name: the second
 * player, who joined at 40, is sent each with its metadata), then looks down at a water block in the floor and uses slot 4 in
 * the air twice (the mobs appear on the water). {@code Item.random} is pinned at tick 1. 130 ticks, no natural spawning.
 */
final class ScenarioEggnamed extends StageMode {
    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void useHeld(Ctx c) throws Exception {
        ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, held.id, held.size, held.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 196);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            // a water block in the floor east of the player
            put(c, px + 1, py - 1, pz, 9, 0);
            giveNamedAt(5, 0, 383, 2, 90, "Porky");
            giveNamedAt(5, 1, 383, 1, 92, "");
            giveAt(5, 2, 383, 2, 91);
            giveNamedAt(5, 3, 383, 1, 93, "Chick");
            giveNamedAt(5, 4, 383, 3, 92, "Water");
            select(8, 0);
            click(10, px + 2, py - 1, pz + 2, 1);
            select(14, 1);
            click(16, px - 2, py - 1, pz + 2, 1);
            select(20, 2);
            click(22, px, py - 1, pz + 3, 1);
            select(26, 3);
            click(28, px + 3, py - 1, pz + 1, 1);
            select(32, 4);
        }
        runGives(c);
        runNamedGives(c);
        if (c.i < 4) return;
        runPlan(c);
        if (c.i == 34) look(c, 270.0F, 61.0F);
        if (c.i == 36 || c.i == 50) useHeld(c);
    }
}
