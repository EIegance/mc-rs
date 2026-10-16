package oracle;

import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "eggmenu" (M3): spawn eggs used in the air on a water block (packet 15 with face 255,
 * {@code ServerPlayerInteractionManager.useItem} after {@code SpawnEggItem.startUsing}) while a menu is open and while an item
 * is in use. The stage (StageBase.clearStage) has water east of the player, a crafting table two blocks west, and at 3 a cow
 * egg stack (slot 4, four), a pig egg stack (slot 3, two) and a bow with an arrow (slots 5, 6); the player looks east at the
 * water at 4. Tick 8: the egg with no menu and nothing in use (a cow on the water, no menu packet beyond the spawn). Tick 12:
 * the crafting table opens (menu 1); 18 and 20: two eggs with the menu open (vanilla sends the player's own menu, id 0,
 * the crafting table stays open); 24 the table closes. 30: the bow is drawn and, in the same tick, the egg is selected
 * and used (an item in use: no menu packet). 36: the table opens again (menu 2); 40: the bow drawn, then the last cow egg
 * used, with the menu open and an item in use. 44: the table closes. 46: the pig egg used with nothing open or in use.
 * {@code Item.random} is pinned at tick 1. 50 ticks, no natural spawning; the second player joins at 40.
 */
final class ScenarioEggmenu extends StageMode {
    void look(Ctx c, float yaw, float pitch) throws Exception {
        PlayerMovePacket.Angles pk = new PlayerMovePacket.Angles();
        pk.yaw = yaw;
        pk.pitch = pitch;
        pk.onGround = true;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) PotionUtil.pinItemRandom(c, 201);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            clearStage(c);
            // a water block in the floor east of the player, a crafting table in the air two blocks west
            put(c, px + 1, py - 1, pz, 9, 0);
            put(c, px - 2, py, pz + 2, 58, 0);
        }
        if (c.i == 3) {
            giveAt(3, 4, 383, 4, 92);
            giveAt(3, 3, 383, 2, 90);
            giveAt(3, 5, 261, 1, 0);
            giveAt(3, 6, 262, 1, 0);
        }
        runGives(c);
        if (c.i < 4) return;
        if (c.i == 4) look(c, 270.0F, 61.0F);
        runPlanEntries(c);
    }

    /** The schedule (the StageBase plan) of this tick; the schedule is set up here, once. */
    boolean planned;

    void runPlanEntries(Ctx c) throws Exception {
        if (!planned) {
            planned = true;
            select(6, 4);
            useAir(8);
            click(12, px - 2, py, pz + 2, 1);
            useAir(18);
            useAir(20);
            close(24, 1);
            select(30, 5);
            useAir(30);
            select(30, 4);
            useAir(30);
            click(36, px - 2, py, pz + 2, 1);
            select(40, 5);
            useAir(40);
            select(40, 4);
            useAir(40);
            close(44, 2);
            select(46, 3);
            useAir(46);
        }
        runPlan(c);
    }
}
