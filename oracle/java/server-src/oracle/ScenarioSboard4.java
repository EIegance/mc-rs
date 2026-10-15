package oracle;

import net.minecraft.entity.living.mob.passive.animal.tameable.TameableEntity;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sboard4" (D226, the scoreboard): tame wolves and teams. Four wild wolves around probe are tamed with bones
 * (a right-click every 3 ticks on the first one that is not tame yet) and made to stand (an empty hand). With probe and
 * probe2 in the red team, probe2 (spawn protected until 100) punches the first wolf at 150 and 162: the wolf hates it and
 * the other wolves, the owner's team being probe2's too, do not take its side ({@code RevengeGoal}: {@code !isInSameTeam});
 * at 215 probe2 leaves the team and punches the third wolf at 230, 242: the others join it against probe2. Probe hits
 * probe2 at 280 (the wolves of probe2's attacker take the owner's side: {@code WolfEntity.shouldAttack} asks
 * {@code PlayerEntity.canAttack}).
 */
final class ScenarioSboard4 extends SboardBase {
    net.minecraft.entity.Entity[] wolves = new net.minecraft.entity.Entity[4];
    int standFrom = -1;

    boolean tame(int k) {
        return ((TameableEntity) wolves[k]).isTamed();
    }

    /** probe2 punches a wolf (the swing, then the attack packet). */
    void hit2(Ctx c, int tick, int k) throws Exception {
        if (c.i != tick) return;
        PlayerEntity p2 = ScenarioSboard2.live(c, "probe2");
        PlayerProbe.queue2(c.conn2, c.lines, c.i, new net.minecraft.network.packet.EntityAnimationPacket(p2, 1));
        net.minecraft.network.packet.PlayerInteractEntityPacket pie = new net.minecraft.network.packet.PlayerInteractEntityPacket();
        pie.playerId = p2.networkId;
        pie.targetId = wolves[k].networkId;
        pie.action = 1;
        PlayerProbe.queue2(c.conn2, c.lines, c.i, pie);
    }

    /** probe2 is put 1 block east of a wolf (recorded as {@code p2at}) the tick before it punches it. */
    void beside(Ctx c, int tick, int k) {
        if (c.i != tick) return;
        PlayerEntity p2 = ScenarioSboard2.live(c, "probe2");
        net.minecraft.entity.Entity w = wolves[k];
        p2.setPositionAndAngles(w.x + 1.0, w.y, w.z, 90.0F, 0.0F);
        c.lines.add("p2at i:" + c.i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
    }

    void before(Ctx c) throws Exception {
        start(c);
        scan(c);
        dirty(c);
        int i = c.i;
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            fill(c, px - 6, py - 1, pz - 6, px + 6, py - 1, pz + 6, 1);
            fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0);
            give(c, 0, 352, 32, 0);
            give(c, 1, 276, 1, 0);
        }
        console(c, 3, "op probe");
        if (i == 4) {
            double[][] at = {{2.5, 2.5}, {-2.5, 2.5}, {2.5, -2.5}, {-2.5, -2.5}};
            for (int k = 0; k < 4; k++) wolves[k] = D157.place(c, 95, c.p.x + at[k][0], c.p.y, c.p.z + at[k][1], 90.0F * k);
        }
        // ---- bones until every wolf is tame (a third of the clicks tame), then the empty hand makes them stand
        if (i >= 6 && i < 120 && (i - 6) % 3 == 0 && standFrom < 0) {
            int first = -1;
            for (int k = 0; k < 4 && first < 0; k++) if (!tame(k)) first = k;
            if (first >= 0) interact(c, wolves[first].networkId, 0);
            else {
                standFrom = i + 3;
                c.lines.add("tamed i:" + i);
            }
        }
        if (standFrom >= 0 && i == standFrom - 2) selectSlot(c, 4);
        if (standFrom >= 0 && i >= standFrom && i < standFrom + 12 && (i - standFrom) % 3 == 0) {
            int k = (i - standFrom) / 3;
            if (((TameableEntity) wolves[k]).isSitting()) interact(c, wolves[k].networkId, 0);
        }
        // ---- probe2 in the owner's team: the wolves do not take the owner's side against it
        many(c, 120, "/scoreboard teams add red", "/scoreboard teams join red probe probe2", "/scoreboard teams option red friendlyfire true", "/scoreboard objectives add kills totalKillCount",
                "/scoreboard objectives add deaths deathCount", "/scoreboard objectives setdisplay sidebar kills");
        beside(c, 149, 0);
        hit2(c, 150, 0);
        beside(c, 161, 0);
        hit2(c, 162, 0);
        many(c, 215, "/scoreboard teams leave probe2");
        beside(c, 229, 2);
        hit2(c, 230, 2);
        beside(c, 241, 2);
        hit2(c, 242, 2);
        if (i == 279) selectSlot(c, 1);
        if (i == 280) interact(c, ScenarioSboard2.live(c, "probe2").networkId, 1);
        many(c, 300, "/scoreboard players list probe", "/scoreboard players list probe2");
        dump(c, 310);
    }
}
