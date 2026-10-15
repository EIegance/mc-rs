package oracle;

import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "sboard3" (D22x, the scoreboard): arrows and teams - the script of "pvpbow" (a player shoots a player with a bow; the
 * victim is spawn protected until 100) with both players in the red team, which does not allow friendly fire. The shooter's
 * team decides about its arrows (the arrow of 130 flies through the victim), the victim's about the blows of a sword
 * (sboard2). From 140 friendly fire is allowed: the arrows hit (the victim is left with 14 health at 101), the second one
 * that hits kills it ("death.attack.arrow" with the victim's display name and the shooter's, playerKillCount and
 * totalKillCount of the shooter, deathCount of the victim); its client respawns it three ticks after.
 */
final class ScenarioSboard3 extends SboardBase {
    boolean respawned = false;
    int deadTicks = 0;
    int respawnTick = 0;

    void before(Ctx c) throws Exception {
        start(c);
        scan(c);
        dirty(c);
        int i = c.i;
        if (i == 2) {
            int px = MathHelper.floor(c.p.x), py = MathHelper.floor(c.p.y), pz = MathHelper.floor(c.p.z);
            fill(c, px - 8, py - 1, pz - 4, px + 4, py - 1, pz + 4, 1);
            fill(c, px - 8, py, pz - 4, px + 4, py + 3, pz + 4, 0);
            give(c, 0, 261, 1, 0);
            give(c, 1, 262, 8, 0);
        }
        console(c, 3, "op probe");
        many(c, 5, "/scoreboard objectives add deaths deathCount Deaths", "/scoreboard objectives add kills totalKillCount Kills", "/scoreboard objectives add pk playerKillCount",
                "/scoreboard objectives setdisplay sidebar kills", "/scoreboard objectives setdisplay list deaths");
        many(c, 6, "/scoreboard teams add red", "/scoreboard teams option red color red", "/scoreboard teams option red friendlyfire false", "/scoreboard teams join red probe probe2");
        PlayerEntity p2 = ScenarioPvp.second(c);
        if (i == 42) {
            p2.setPositionAndAngles(c.p.x - 4.5, c.p.y, c.p.z, 90.0F, 0.0F);
            c.lines.add("p2at i:" + i + " d:" + ScenarioPvp.hex(p2.x) + " d:" + ScenarioPvp.hex(p2.y) + " d:" + ScenarioPvp.hex(p2.z) + " f:" + ScenarioPvp.hexf(p2.yaw) + " f:" + ScenarioPvp.hexf(p2.pitch));
        }
        if (i == 101) {
            p2.setHealth(14.0F);
            c.lines.add("p2health i:" + i + " f:" + ScenarioPvp.hexf(p2.getHealth()));
        }
        many(c, 140, "/scoreboard teams option red friendlyfire true");
        // the shooter aims at the victim's middle when it draws, and holds the bow's use for 20 ticks
        if (i == 43 || i == 109 || i == 131 || i == 153 || i == 175) ScenarioBow.aim(c, p2);
        if (i == 44 || i == 110 || i == 132 || i == 154 || i == 176) ScenarioBow.useBow(c);
        if (i == 64 || i == 130 || i == 152 || i == 174 || i == 196) ScenarioBow.release(c);
        if (p2 != null && p2.getHealth() <= 0 && !respawned && ++deadTicks == 3) {
            respawned = true;
            respawnTick = i;
            ScenarioSboard2.clientStatus(c, i, true);
        }
        if (i == 215) many(c, i, "/scoreboard players list probe", "/scoreboard players list probe2");
        dump(c, 225);
    }
}
