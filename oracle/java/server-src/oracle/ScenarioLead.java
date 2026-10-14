package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "lead" (D184): leads, leashed mobs and the knot on a fence. At 2 a stone floor with clear air above is set
 * around the player (x -18..+9, z -9..+9), a fence stands 2 blocks east of it, six mobs stand on the floor (a cow, a pig, a
 * sheep, a chicken, an iron golem and a wolf, 2 to 4 blocks away) and the hotbar gets 12 leads in slot 0. The player selects
 * the slot at 3 and right-clicks the mobs with the lead at 4 to 9: each is tied to it (entity move packets 39 and the
 * trackers' attach packets, one lead used up each). The mobs wander on their leashes (the walk to the holder from 4
 * blocks, the pull from 6) while the second player joins at 40 (it sees them leashed). At 45 the fence is right-clicked
 * with the lead in hand: the knot is made and every mob the player leads is tied to it. At 60 the leashed pig is clicked
 * with the lead (nothing: it is led already), at 62 the knot is clicked with the lead in hand and no mob in the player's
 * lead (the knot goes, the mobs are freed on their next tick and each drops a lead); at 70 the player leads the cow
 * again and at 74 frees it by clicking it with an empty hand (slot 1); at 80 the cow is led again and at 82 a lead is used on the fence (the knot again), at 86 the empty hand
 * clicks the knot (it goes); at 90 the cow is led again, at 95 the server moves the player 8 blocks away (the pull) and at 105 another 8
 * (the lead breaks and drops). At 107 the server moves the player back 16 blocks; at 110 the cow is led again, at 112 a click
 * with wheat in hand frees it (and does not feed it), at 114 it is led again and at 116 a click on the fence while sneaking
 * (115 to 117) ties it to a new knot (the lead item's own use). The static {@code Item.random} is pinned. 130 ticks.
 */
final class ScenarioLead extends Scenario {
    int px, py, pz;
    int[] ids = new int[6];

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("wfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id);
    }

    int mob(Ctx c, int kind, double x, double y, double z) {
        MobEntity m = (MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        c.lines.add("cmob i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z));
        return m.networkId;
    }

    /** A click on an entity with the lead selected; the slot's stack is what the client says it holds. */
    void clickMob(Ctx c, int target) throws Exception {
        interact(c, target, 0);
    }

    /** A click on the fence's top with the item in hand (item -1: none). */
    void clickFence(Ctx c, int item, int count) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 2, py, pz, 1, item, count, 0, 0.5F, 1.0F, 0.5F));
    }

    /** The server moves the player (networkHandler.teleport), recorded as ptp; the client answers with its position next tick. */
    void tp(Ctx c, double dx) {
        double x = c.p.x + dx, y = c.p.y, z = c.p.z;
        c.p.networkHandler.teleport(x, y, z, c.p.yaw, c.p.pitch);
        c.lines.add("ptp i:" + c.i + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + Integer.toHexString(Float.floatToRawIntBits(c.p.yaw)) + " f:" + Integer.toHexString(Float.floatToRawIntBits(c.p.pitch)));
    }

    int tpTick = -10;

    /** The client starts (1) or stops (2) sneaking. */
    void sneak(Ctx c, int action) throws Exception {
        net.minecraft.network.packet.PlayerMovementActionPacket pk = new net.minecraft.network.packet.PlayerMovementActionPacket();
        pk.id = c.p.networkId;
        pk.action = action;
        pk.data = 0;
        PlayerProbe.queue(c.conn, c.lines, c.i, pk);
    }

    void before(Ctx c) throws Exception {
        if (c.i == tpTick + 1) {
            // the client answers the teleport with its new position
            PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(c.p.x, c.p.y, c.p.y + 1.62, c.p.z, c.p.yaw, c.p.pitch, true));
        } else {
            standStill(c);
        }
        if (c.i == 1) PotionUtil.pinItemRandom(c, 184);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            fill(c, px - 18, py - 1, pz - 9, px + 9, py - 1, pz + 9, 1);
            fill(c, px - 18, py, pz - 9, px + 9, py + 6, pz + 9, 0);
            fill(c, px + 2, py, pz, px + 2, py, pz, 85);
            c.p.inventory.items[0] = new ItemStack(420, 12, 0);
            c.lines.add("give i:" + c.i + " i:0 i:420 i:12 i:0");
            c.p.inventory.items[2] = new ItemStack(296, 5, 0);
            c.lines.add("give i:" + c.i + " i:2 i:296 i:5 i:0");
        }
        if (c.i == 3) {
            ids[0] = mob(c, 92, px + 2.5, py, pz + 1.5);
            ids[1] = mob(c, 90, px + 2.5, py, pz - 1.5);
            ids[2] = mob(c, 91, px + 3.5, py, pz + 2.5);
            ids[3] = mob(c, 93, px + 3.5, py, pz - 2.5);
            ids[4] = mob(c, 99, px + 1.5, py, pz + 3.5);
            ids[5] = mob(c, 95, px + 1.5, py, pz - 3.5);
            selectSlot(c, 0);
        }
        if (c.i >= 5 && c.i <= 10) clickMob(c, ids[c.i - 5]);
        if (c.i == 45) clickFence(c, 420, 6);
        if (c.i == 60) clickMob(c, ids[1]);
        if (c.i == 62) {
            // the knot is the one entity near the fence that is not a mob: found by its network id after the click at 45
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.decoration.LeadKnotEntity) interact(c, ((net.minecraft.entity.Entity) o).networkId, 0);
            }
        }
        if (c.i == 70) clickMob(c, ids[0]);
        if (c.i == 73) selectSlot(c, 1);
        if (c.i == 74) clickMob(c, ids[0]);
        if (c.i == 79) selectSlot(c, 0);
        if (c.i == 80) {
            clickMob(c, ids[0]);
        }
        if (c.i == 82) clickFence(c, 420, 4);
        if (c.i == 85) {
            selectSlot(c, 1);
        }
        if (c.i == 86) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.decoration.LeadKnotEntity) interact(c, ((net.minecraft.entity.Entity) o).networkId, 0);
            }
        }
        if (c.i == 88) selectSlot(c, 0);
        if (c.i == 90) clickMob(c, ids[0]);
        // the player is moved away from the led cow: the pull from 6 blocks, then the break from 10
        if (c.i == 95) {
            tp(c, -8.0);
            tpTick = 95;
        }
        if (c.i == 105) {
            tp(c, -8.0);
            tpTick = 105;
        }
        if (c.i == 107) {
            tp(c, 16.0);
            tpTick = 107;
        }
        if (c.i == 110) clickMob(c, ids[0]);
        if (c.i == 111) selectSlot(c, 2);
        if (c.i == 112) clickMob(c, ids[0]);
        if (c.i == 113) selectSlot(c, 0);
        if (c.i == 114) clickMob(c, ids[0]);
        if (c.i == 115) sneak(c, 1);
        if (c.i == 116) clickFence(c, 420, 4);
        if (c.i == 117) sneak(c, 2);
    }
}
