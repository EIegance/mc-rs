package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "b4tail2" (B4c): {@link ScenarioB4endout} (entities out of the End by end portal blocks, into the overworld at the coordinates
 * times 8) with the entities whose tick goes on in the destination: {@code changeDimension(1)} returns into the middle of {@code
 * Entity.move}, so the rest of the move and of the tick runs in the OVERWORLD, on the removed old object, in the cell that {@code
 * PlayerManager.changeDimension} put it in. One portal block per entity (two apart, so the overworld cells are 16 apart), each with a
 * stone room in the overworld (set at the 12th tick after the arrival): an item 24 ticks old (its 25th tick) in a cage of lava (the
 * lava branch of {@code ItemEntity.tick}: the fizz), a rocket (its launch sound), falling sand that lands in the same tick (it places a
 * block in the overworld), a primed TNT with a fuse of 0 (it explodes there), an orb, an arrow. A second player stands in a small room
 * between the first two, where the sounds are heard (the view distance is 4).
 */
final class ScenarioB4tail2 extends ScenarioB4endout {
    final MpPlayers mp = new MpPlayers();
    int p3dim = 0;
    int[] base;

    ScenarioB4tail2() {
        zoff = 0;
        script = new int[][]{{401, 24}, {22, 0}, {403, 5}, {402, 0}, {2, 3}, {10, 0}};
    }

    boolean pnbt() {
        return false;
    }

    void start(Ctx c) throws Exception {
        c.lines.add("viewdist i:4");
    }

    Entity ent(Ctx c, int dim, int kind, double x, double y, double z, double vx, double vy, double vz, int extra) {
        if (kind < 401) return super.ent(c, dim, kind, x, y, z, vx, vy, vz, extra);
        return ScenarioB4tail.tailEnt(c, dim, kind, x, y, z, vx, vy, vz, extra);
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

    void afterScript(Ctx c) throws Exception {
        p3tick(c);
    }

    /** The overworld cell column of entity {@code k}: the End coordinates times 8 (the entity stands on the cell border). */
    int dx(int k) {
        return 8 * (base[0] + 2 * k) + 4;
    }

    int dz() {
        return 8 * base[2] + 4;
    }

    /** A room of stone in the overworld around the destination cell column (dx, dy, dz): 4 x 3 x 4 of air, or a 2 x 2 x 2 cage of lava. */
    void room(Ctx c, int x, int y, int z, boolean lava) {
        for (int a = x - 4; a <= x + 3; a++) for (int b = y - 1; b <= y + 4; b++) for (int d = z - 4; d <= z + 3; d++) put(c, 0, a, b, d, 1, 0, 2);
        if (lava) {
            for (int a = x - 1; a <= x; a++) for (int b = y; b <= y + 1; b++) for (int d = z - 1; d <= z; d++) put(c, 0, a, b, d, 11, 0, 2);
        } else {
            for (int a = x - 2; a <= x + 1; a++) for (int b = y; b <= y + 2; b++) for (int d = z - 2; d <= z + 1; d++) put(c, 0, a, b, d, 0, 0, 2);
        }
    }

    void script(Ctx c, int dim) throws Exception {
        int i = c.i;
        if (i == 3) mp.login(c, 3, 3);
        if (dim != 1) {
            super.script(c, dim);
            return;
        }
        if (since == 10) {
            base = new int[]{MathHelper.floor(me(c).x) + 2, MathHelper.floor(me(c).y), MathHelper.floor(me(c).z) + zoff};
            for (int k = 0; k < script.length; k++) {
                put(c, 1, base[0] + 2 * k, base[1], base[2], 119, 0, 2, true);
            }
            // the second player: between the first two rooms (it hears what happens there); the overworld's chunks there load round it
            int px = dx(0) + 8;
            ServerPlayerEntity p3 = mp.of(c, 3);
            p3.setPositionAndAngles(px + 0.5, base[1], dz() + 0.5, 0.0F, 0.0F);
            p3.abilities.invulnerable = true;
            c.lines.add("mpat i:" + i + " i:3 d:" + d(p3.x) + " d:" + d(p3.y) + " d:" + d(p3.z) + " f:" + f(p3.yaw) + " f:" + f(p3.pitch));
            c.lines.add("mpinvul i:" + i + " i:3");
            // the cells the effects are seen in
            watch(0, dx(2), base[1], dz());
            watch(0, dx(2), base[1] - 1, dz());
        }
        if (base != null && since == 12) {
            // (a slab under each portal block: what falls lands in the cell of the portal block)
            for (int k = 0; k < script.length; k++) put(c, 1, base[0] + 2 * k, base[1] - 1, base[2], 1, 0, 2);
            // the stone rooms of the overworld, now that the second player's chunks are there
            for (int k = 0; k < script.length; k++) room(c, dx(k), base[1], dz(), k == 0);
            int px = dx(0) + 8;
            for (int a = px - 3; a <= px + 3; a++) for (int b = base[1] - 1; b <= base[1] + 4; b++) for (int d = dz() - 3; d <= dz() + 3; d++) put(c, 0, a, b, d, 1, 0, 2);
            for (int a = px - 2; a <= px + 2; a++) for (int b = base[1]; b <= base[1] + 2; b++) for (int d = dz() - 2; d <= dz() + 2; d++) put(c, 0, a, b, d, 0, 0, 2);
        }
        if (base != null && since >= 15 && (since - 15) % 5 == 0 && (since - 15) / 5 < script.length) {
            int k = (since - 15) / 5;
            int[] s = script[k];
            ent(c, 1, s[0], base[0] + 2 * k + 0.5, base[1] + 0.1, base[2] + 0.5, 0.0, 0.0, 0.0, s[1]);
        }
        step(c, 0, 0, true);
    }
}
