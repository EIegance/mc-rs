package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "doloot" (parity audit, combat): a player's experience orbs when it dies depend on the gamerule doMobLoot
 * ({@code LivingEntity.tickPostDeath}: {@code ... && getGameRules().getBoolean("doMobLoot")}). Four deaths in a row at easy
 * difficulty (round k of 70 ticks from 60): the rule true (k 0, 2) and false (k 1, 3); each round gives the player 10 levels
 * (console {@code xp 10L probe}), sets the rule, and kills it by {@code /kill} at 6; the respawn follows at 60.
 */
final class ScenarioDoloot extends ScenarioDead {
    static final int T0 = 60;
    static final int ROUND = 70;
    static final int ROUNDS = 4;

    int difficulty() {
        return 1;
    }

    void before(Ctx c) throws Exception {
        begin(c);
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            stage(c);
            give(c, 0, 267, 1, 0);
        }
        console(c, 3, "op probe");
        chat(c, 5, "/difficulty " + difficulty());
        if (i < T0 || i >= T0 + ROUND * ROUNDS) return;
        int k = (i - T0) / ROUND;
        int t = (i - T0) % ROUND;
        if (t == 0) tp(c, px + 0.5, py, pz + 0.5);
        if (t == 2) console(c, i, "gamerule doMobLoot " + (k % 2 == 0 ? "true" : "false"));
        if (t == 3) console(c, i, "xp 10L probe");
        if (t == 6) chat(c, i, "/kill");
        if (t == 60) respawnPacket(c, 1);
        if (t == 63) {
            net.minecraft.server.entity.living.player.ServerPlayerEntity m = me(c);
            confirm = new double[]{m.x, m.y, m.z, m.yaw, m.pitch};
            confirmAt = i + 1;
        }
    }
}
