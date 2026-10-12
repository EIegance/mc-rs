package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.Packet;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "survival" (D128): the survival hazards, one life each; the first player dies of one thing after another and
 * asks to respawn 3 ticks after each death (the client echoes the respawn teleport). {@code t} below is the tick of the
 * life (0 = the first tick the new player is seen), night all along. A life's hazards start at about 60 (the spawn
 * protection ends; a fall is not held back by it).
 * <pre>
 *   0 lava       a lava pit around the player (4 + 15 s of fire, armour does not matter) until it dies
 *   1 fall       health 8, a 12 deep shaft under the player: a simulated client falls down it (death.fell.accident)
 *   2 drowning   a water pit, air 50: drowning damage, the water goes away (the air is refilled), comes back, death
 *   3 zombie     health 1 at 55, a zombie 2 blocks away
 *   4 skeleton   health 1 at 55, a skeleton with a bow 3 blocks away
 *   5 creeper    a creeper 4 blocks away at 45 (the explosion kills)
 *   6 TNT        primed TNT (no igniter) in the player's cell at 3 (explodes at about 83, 1 damage), health 1 at 50
 *   7 misc       cactus in the player's cell (4 hits), a stone block (suffocation, 4 hits), fire on netherrack, water
 *                (put out), then the 12 deep shaft: a fall after other damage (death.fell.killer)
 *   8 starvation hard difficulty, food 0, health 1
 * </pre>
 * Everything the probe sets is recorded: {@code hfill i:tick x0 y0 z0 x1 y1 z1 i:id i:meta} (flags 2),
 * {@code hhealth i:tick f:value}, {@code hfood i:tick i:value}, {@code hbreath i:tick i:value}, {@code hdiff i:tick i:value},
 * {@code hmob i:tick i:kind d:x d:y d:z f:yaw}, {@code hequip i:tick i:slot i:item} (the last mob), {@code htnt i:tick d:x d:y d:z}, {@code hclear i:tick} (every mob removed).
 */
final class ScenarioSurvival extends Scenario {
    static final int LIVES = 9;
    static final int DEPTH = 12;

    ServerPlayerEntity last;
    int base, life, deadAt = -1;
    int px, py, pz;
    boolean falling;
    double fx, fy, fz, fvy, floorTop;

    static String d(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String f(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    ServerPlayerEntity cur(Ctx c) {
        return ((ServerPlayNetworkHandler) c.conn.listener).player;
    }

    boolean teleported(Object handler) throws Exception {
        java.lang.reflect.Field fl = Names.field(ServerPlayNetworkHandler.class, "teleported");
        fl.setAccessible(true);
        return fl.getBoolean(handler);
    }

    void fill(Ctx c, int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++) for (int y = y0; y <= y1; y++) for (int z = z0; z <= z1; z++) c.world.setBlockWithMetadata(x, y, z, id, meta, 2);
        c.lines.add("hfill i:" + c.i + " i:" + x0 + " i:" + y0 + " i:" + z0 + " i:" + x1 + " i:" + y1 + " i:" + z1 + " i:" + id + " i:" + meta);
    }

    /** Stone floor under the player and air around it. */
    void stage(Ctx c, ServerPlayerEntity p, int r) {
        stage(c, p, r, 1);
    }

    /** The floor of the given block (obsidian survives an explosion: the player is not kicked for floating). */
    void stage(Ctx c, ServerPlayerEntity p, int r, int floor) {
        px = MathHelper.floor(p.x);
        py = MathHelper.floor(p.y);
        pz = MathHelper.floor(p.z);
        fill(c, px - r, py - 1, pz - r, px + r, py - 1, pz + r, floor, 0);
        fill(c, px - r, py, pz - r, px + r, py + 4, pz + r, 0, 0);
    }

    /** A pit: stone around and over the player's two cells, the fluid in them. */
    void pit(Ctx c, int fluid) {
        fill(c, px - 1, py, pz - 1, px + 1, py + 2, pz + 1, 1, 0);
        fill(c, px, py, pz, px, py + 1, pz, fluid, 0);
    }

    void health(Ctx c, ServerPlayerEntity p, float v) {
        p.setHealth(v);
        c.lines.add("hhealth i:" + c.i + " f:" + f(v));
    }

    void breath(Ctx c, ServerPlayerEntity p, int v) {
        p.setBreath(v);
        c.lines.add("hbreath i:" + c.i + " i:" + v);
    }

    void food(Ctx c, ServerPlayerEntity p, int v) throws Exception {
        java.lang.reflect.Field fl = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        fl.setAccessible(true);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        fl.setInt(hm.get(p), v);
        c.lines.add("hfood i:" + c.i + " i:" + v);
    }

    void difficulty(Ctx c, int v) {
        c.world.difficulty = v;
        c.lines.add("hdiff i:" + c.i + " i:" + v);
    }

    net.minecraft.entity.living.mob.MobEntity mob(Ctx c, int kind, int bx, int by, int bz) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.lines.add("hmob i:" + c.i + " i:" + kind + " d:" + d(bx + 0.5) + " d:" + d((double) by) + " d:" + d(bz + 0.5) + " f:" + f(0.0F));
        return m;
    }

    void startFall(Ctx c, ServerPlayerEntity p) {
        fill(c, px, py - DEPTH, pz, px, py - 1, pz, 0, 0);
        fill(c, px, py - DEPTH - 1, pz, px, py - DEPTH - 1, pz, 1, 0);
        falling = true;
        fx = p.x;
        fy = p.y;
        fz = p.z;
        fvy = 0.0;
        floorTop = py - DEPTH;
    }

    /** What a falling client sends: its position every tick, on the ground at the end. */
    void fallStep(Ctx c, ServerPlayerEntity p) throws Exception {
        fvy = (fvy - 0.08) * 0.98;
        double ny = fy + fvy;
        boolean ground = false;
        if (ny <= floorTop) {
            ny = floorTop;
            ground = true;
            falling = false;
        }
        fy = ny;
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(fx, ny, ny + 1.62, fz, p.yaw, p.pitch, ground));
    }

    void before(Ctx c) throws Exception {
        ServerPlayerEntity p = cur(c);
        // the current body as the previous tick left it (the probe's own pstate follows the first body only)
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        net.minecraft.entity.living.player.HungerManager hunger = (net.minecraft.entity.living.player.HungerManager) hm.get(p);
        java.lang.reflect.Field exf = Names.field(net.minecraft.entity.living.player.HungerManager.class, "exhaustion");
        exf.setAccessible(true);
        java.lang.reflect.Field flf = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        flf.setAccessible(true);
        c.lines.add("hstate i:" + c.i + " d:" + d(p.x) + " d:" + d(p.y) + " d:" + d(p.z) + " d:" + d(p.velocityX) + " d:" + d(p.velocityY) + " d:" + d(p.velocityZ)
                + " f:" + f(p.getHealth()) + " i:" + flf.getInt(hunger) + " f:" + f(exf.getFloat(hunger)) + " f:" + f(p.fallDistance) + " z:" + (p.onGround ? 1 : 0));
        if (c.i == 1) {
            last = p;
            base = 0;
        } else if (p != last) {
            last = p;
            base = c.i;
            life++;
            deadAt = -1;
            falling = false;
        }
        // the client: the respawn echo, then its position flags or the fall
        if (c.i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
        }
        if (falling) {
            fallStep(c, p);
        } else {
            standStill(c);
        }
        if (p.getHealth() <= 0.0F) {
            if (deadAt < 0) deadAt = c.i;
            if (c.i == deadAt + 3) {
                java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
                new java.io.DataOutputStream(bo).writeByte(1);
                Packet cs = new net.minecraft.network.packet.ClientStatusPacket();
                cs.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
                PlayerProbe.queue(c.conn, c.lines, c.i, cs);
            }
            return;
        }
        int t = c.i - base;
        if (c.i == 1) {
            c.world.getData().setTimeOfDay(15000L);
            difficulty(c, 2);
        }
        if (t == 1 && life > 0) {
            // the mobs of the life before go
            java.util.List<net.minecraft.entity.Entity> gone = new java.util.ArrayList<net.minecraft.entity.Entity>();
            for (Object o : c.world.entities) if (o instanceof net.minecraft.entity.living.mob.MobEntity) gone.add((net.minecraft.entity.Entity) o);
            for (net.minecraft.entity.Entity e : gone) e.remove();
            c.lines.add("hclear i:" + c.i);
        }
        switch (life) {
            case 0:
                if (t == 2) stage(c, p, 3);
                if (t == 3) pit(c, 11);
                break;
            case 1:
                if (t == 2) stage(c, p, 3);
                if (t == 3) health(c, p, 8.0F);
                if (t == 5) startFall(c, p);
                break;
            case 2:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    pit(c, 9);
                    health(c, p, 5.0F);
                    breath(c, p, 50);
                }
                if (t == 30) fill(c, px, py, pz, px, py + 1, pz, 0, 0);
                if (t == 45) {
                    fill(c, px, py, pz, px, py + 1, pz, 9, 0);
                    breath(c, p, 50);
                }
                break;
            case 3:
                if (t == 2) stage(c, p, 3);
                if (t == 40) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 55) health(c, p, 1.0F);
                break;
            case 4:
                if (t == 2) stage(c, p, 8);
                if (t == 30) {
                    net.minecraft.entity.living.mob.MobEntity m = mob(c, 51, px - 3, py, pz);
                    m.setEquipment(0, new ItemStack(261, 1, 0));
                    c.lines.add("hequip i:" + c.i + " i:0 i:261");
                    c.world.addEntity(m);
                }
                if (t == 55) health(c, p, 1.0F);
                break;
            case 5:
                if (t == 2) stage(c, p, 3, 49);
                if (t == 45) c.world.addEntity(mob(c, 50, px + 4, py, pz));
                break;
            case 6:
                if (t == 2) stage(c, p, 3, 49);
                if (t == 3) {
                    c.world.addEntity(new net.minecraft.entity.PrimedTntEntity(c.world, p.x, p.y, p.z, null));
                    c.lines.add("htnt i:" + c.i + " d:" + d(p.x) + " d:" + d(p.y) + " d:" + d(p.z));
                }
                if (t == 50) health(c, p, 1.0F);
                break;
            case 7:
                if (t == 2) stage(c, p, 3);
                if (t == 3) fill(c, px, py, pz, px, py, pz, 81, 0);
                if (t == 100) fill(c, px, py, pz, px, py, pz, 0, 0);
                if (t == 104) fill(c, px, py, pz, px, py, pz, 1, 0);
                if (t == 136) fill(c, px, py, pz, px, py, pz, 0, 0);
                if (t == 140) {
                    fill(c, px, py - 1, pz, px, py - 1, pz, 87, 0);
                    fill(c, px, py, pz, px, py, pz, 51, 0);
                }
                if (t == 172) fill(c, px, py, pz, px, py, pz, 9, 0);
                if (t == 180) fill(c, px, py, pz, px, py, pz, 0, 0);
                if (t == 183) health(c, p, 5.0F);
                if (t == 184) startFall(c, p);
                break;
            case 8:
                if (t == 2) {
                    difficulty(c, 3);
                    health(c, p, 1.0F);
                    food(c, p, 0);
                }
                break;
            default:
                break;
        }
    }
}
