package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "itemmenu" (M4): the items of {@code ServerPlayerInteractionManager.useItem} that are used in the air (packet 15 with
 * face 255) while a chest is open, while a bow is drawn (an item in use), and with nothing open (a fishing rod reeled in from the
 * ground, a carrot on a stick on a pig that the player rides). The stage (StageBase.clearStage) has water east of the player and
 * a chest two blocks west; the player looks east and down at the water. Tick 10: the chest opens (menu 1). 12..24: one stack per
 * tick in slot 0 (snowball, egg, ender pearl, splash potion, XP bottle, glass bottle, boat on the water, empty bucket on the water,
 * carrot on a stick, empty map, leather helmet, eye of ender, fishing rod), used with nothing in use: vanilla sends the player's
 * own menu (id 0) when the stack changed, the chest stays open. 26..39: the bow is drawn in the same tick and each stack (the
 * same list, then leather boots) is used with the bow in use: no menu packet. 42: the chest closes. 44: a snowball with nothing
 * open or in use. 46: the player looks straight down; a fishing rod is cast (no change) and reeled in (the bobber on the ground:
 * the rod takes damage). 50: a pig (the stage's floor, two blocks south) gets a saddle (slot 0) and the player, holding a carrot on
 * a stick (slot 1), mounts it (52, 54); the stick is used on the pig at 56, 58 and 60 (each wears it by 7, nothing open or in use).
 * {@code Item.random} is pinned at tick 1. 64 ticks, no natural spawning; the second player joins at 40.
 */
final class ScenarioItemmenu extends StageMode {
    /** {id, count, damage} of the stacks used in the air, one per tick (slot 0). */
    static final int[][] ITEMS = {
        {332, 4, 0}, {344, 2, 0}, {368, 2, 0}, {373, 1, 16385}, {384, 2, 0}, {374, 1, 0}, {333, 1, 0}, {325, 1, 0},
        {398, 1, 0}, {395, 1, 0}, {298, 1, 0}, {381, 1, 0}, {346, 1, 0},
    };
    /** The bow phase: the same stacks, then leather boots (the helmet is worn by then: nothing changes). */
    static final int[][] BOW_ITEMS = {
        {332, 4, 0}, {344, 2, 0}, {368, 2, 0}, {373, 1, 16385}, {384, 2, 0}, {374, 1, 0}, {333, 1, 0}, {325, 1, 0},
        {398, 1, 0}, {395, 1, 0}, {298, 1, 0}, {381, 1, 0}, {346, 1, 0}, {301, 1, 0},
    };
    static final int CHEST_OPEN = 10, CHEST0 = 12, BOW0 = 26, CLOSE = 42, CONTROL = 44, ROD = 46, PIG = 50, SADDLE = 51;
    static final int MOUNT = 54, STICK0 = 56;

    /** The pig's network id (0 until it spawns at {@link #PIG}). */
    int pig = -1;

    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 202);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            // a water block in the floor east of the player, a chest in the air two blocks west
            put(c, px + 1, py - 1, pz, 9, 0);
            put(c, px - 2, py, pz + 2, 54, 0);
        }
        if (c.i == 3) {
            giveAt(3, 5, 261, 1, 0);
            giveAt(3, 6, 262, 1, 0);
        }
        runGives(c);
        if (c.i < 4) return;
        if (c.i == 4) look(c, 270.0F, 61.0F);
        if (c.i == ROD) look(c, 270.0F, 90.0F);
        if (c.i == PIG) {
            // the pig, two blocks south of the player on the stage floor
            net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(90, c.world);
            m.setPositionAndAngles(px + 0.5, py, pz + 2.5, 0.0F, 0.0F);
            c.world.addEntity(m);
            pig = m.networkId;
            c.lines.add("mobat i:" + c.i + " i:90 d:" + Long.toHexString(Double.doubleToRawLongBits(px + 0.5)) + " d:" + Long.toHexString(Double.doubleToRawLongBits((double) py))
                    + " d:" + Long.toHexString(Double.doubleToRawLongBits(pz + 2.5)) + " f:0");
        }
        if (c.i == SADDLE + 1) interact(c, pig, 0);
        if (c.i == MOUNT) interact(c, pig, 0);
        runPlanEntries(c);
    }

    /** The schedule (the StageBase plan) of this tick; the schedule is set up here, once. */
    boolean planned;

    void runPlanEntries(Ctx c) throws Exception {
        if (!planned) {
            planned = true;
            click(CHEST_OPEN, px - 2, py, pz + 2, 1);
            for (int k = 0; k < ITEMS.length; k++) {
                int t = CHEST0 + k;
                giveAt(t, 0, ITEMS[k][0], ITEMS[k][1], ITEMS[k][2]);
                select(t, 0);
                useAir(t);
            }
            for (int k = 0; k < BOW_ITEMS.length; k++) {
                int t = BOW0 + k;
                giveAt(t, 0, BOW_ITEMS[k][0], BOW_ITEMS[k][1], BOW_ITEMS[k][2]);
                select(t, 5);
                useAir(t);
                select(t, 0);
                useAir(t);
            }
            close(CLOSE, 1);
            giveAt(CONTROL, 0, 332, 1, 0);
            select(CONTROL, 0);
            useAir(CONTROL);
            giveAt(ROD, 0, 346, 1, 0);
            select(ROD, 0);
            useAir(ROD);
            useAir(ROD + 1);
            giveAt(PIG, 0, 329, 1, 0);
            giveAt(PIG, 1, 398, 1, 0);
            select(SADDLE, 0);
            select(MOUNT - 1, 1);
            select(STICK0, 1);
            useAir(STICK0);
            useAir(STICK0 + 2);
            useAir(STICK0 + 4);
        }
        runPlan(c);
    }
}
