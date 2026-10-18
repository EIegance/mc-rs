package oracle;

import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4mp2" (B4): entities from the NETHER into the End, with a player in each: {@code probe} goes to the Nether through a lone
 * portal block, {@code probe3} (joined at 3) goes to the End through an end portal block in its cell. In the Nether an end portal block
 * (set with the force the dragon's exit portal uses: the block removes itself outside the overworld otherwise) stands three blocks from
 * the first player; from 15 ticks after its arrival, every 5 ticks, an entity is made in it: {@code EndPortalBlock.onEntityCollision} ->
 * {@code changeDimension(1)} from the Nether ({@code PlayerManager.changeDimension} with the old dimension -1: the End's forced spawn
 * point, the platform for the old object, a copy from its NBT), onto the platform where the second player stands.
 */
class ScenarioB4mp2 extends ScenarioDims {
    final MpPlayers mp = new MpPlayers();
    int px, py, pz;
    int hops = 0;
    int p3dim = 0;
    int[] block;
    int[][] script = {{90, 0}, {52, 0}, {50, 0}, {57, 0}, {92, 0}, {120, 0}, {1, 0}, {2, 3}, {42, 0}};

    boolean pnbt() {
        return false;
    }

    void arrived(Ctx c, int dim) {
        hops++;
    }

    void p3step(Ctx c, boolean ground) throws Exception {
        ServerPlayerEntity p = mp.of(c, 3);
        mp.send(c, 3, new net.minecraft.network.packet.PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, ground));
    }

    void p3tick(Ctx c) throws Exception {
        if (!mp.active[3]) return;
        ServerPlayerEntity p = mp.of(c, 3);
        if (p == null) return;
        int i = c.i;
        if (i == mp.loginTick[3] + 1) {
            mp.answer(c, 3, p);
            p3dim = p.dimension;
            return;
        }
        if (i <= mp.loginTick[3] + 1) return;
        if (p.dimension != p3dim) {
            p3dim = p.dimension;
            p3step(c, false);
            return;
        }
        p3step(c, true);
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 2) {
            px = MathHelper.floor(me(c).x);
            py = MathHelper.floor(me(c).y);
            pz = MathHelper.floor(me(c).z);
            invulnerable(c);
        }
        if (i == 3) mp.login(c, 3, 3);
        if (i == 7) {
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 4.5, py, pz + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
        }
        if (i == 9) {
            put(c, 0, px, py, pz, 90, 0, 2);
            ServerPlayerEntity p3 = mp.of(c, 3);
            put(c, 0, MathHelper.floor(p3.x), MathHelper.floor(p3.y), MathHelper.floor(p3.z), 119, 0, 2);
        }
        if (hops == 1 && dim == -1) {
            if (since == 10) {
                // the end portal block, three blocks from the player (forced: it would remove itself)
                block = new int[]{MathHelper.floor(me(c).x) + 3, MathHelper.floor(me(c).y), MathHelper.floor(me(c).z)};
                put(c, -1, block[0], block[1], block[2], 119, 0, 2, true);
            }
            if (since >= 15 && (since - 15) % 5 == 0 && (since - 15) / 5 < script.length) {
                int[] s = script[(since - 15) / 5];
                ent(c, -1, s[0], block[0] + 0.5, block[1] + 0.1, block[2] + 0.5, 0.0, 0.0, 0.0, s[1]);
            }
        }
        step(c, 0, 0, true);
    }

    void afterScript(Ctx c) throws Exception {
        p3tick(c);
    }
}
