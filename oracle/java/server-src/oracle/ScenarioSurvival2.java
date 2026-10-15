package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.network.packet.Packet;
import net.minecraft.network.packet.PlayerMovePacket;
import net.minecraft.server.entity.living.player.ServerPlayerEntity;
import net.minecraft.server.network.handler.ServerPlayNetworkHandler;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "survival2" (D132): armour and the gaps of "survival". One life each; the first player dies of something and
 * asks to respawn 3 ticks after each death (as in "survival"). {@code t} is the tick of the life; night all along.
 * <pre>
 *   0 zombie     iron chestplate + leather helmet, a zombie hits (armour reduction, wear), health 3 at 62, dies
 *   1 arrow      iron leggings + diamond boots, a skeleton with a bow, health 12 at 55
 *   2 TNT, fall  iron chestplate + leather boots, TNT 3 blocks away (explosion), then a 12 deep fall (bypasses armour)
 *   3 break      iron chestplate and leather helmet worn out (one more point breaks them), chain boots, a zombie
 *   4 equip      right-clicking armour: a helmet, a second helmet (the slot is taken), a chestplate; a zombie kills
 *   5 block      sword blocking (right-click), a zombie hits, the sword is released, hits again
 *   6 suffocate  stone in the player's cell and the eye cell (in-wall damage)
 *   7 void       the column under the player dug out to the void, a fall to y < -64
 *   8 ladder     a 12 deep fall that lands on a ladder (death.fell.accident.ladder)
 *   9 fire       setOnFireFor(3) burns out on the ground; setOnFireFor(10) then a walk into water (the fizz); out of world
 *  10 assist     a zombie hit, then a 12 deep fall (death.fell.assist)
 *  11 combat     a zombie hit, 110 ticks without damage (the tracker keeps a combat for 300), a 12 deep fall
 *  12 reset      burning (one point), 110 ticks without damage (the tracker resets after 100), a 12 deep fall
 *  13 sleep      in a bed at night (a zombie that cannot reach the sleeper), TNT hurts the sleeper (wakes), out of world
 * </pre>
 * Everything the probe sets is recorded: {@code hfill}, {@code hhealth}, {@code hfood}, {@code hbreath}, {@code hdiff},
 * {@code hmob}, {@code hequip}, {@code htnt}, {@code hclear} as in "survival" (hclear also removes the item entities),
 * {@code hitem i:tick i:slot i:id i:size i:meta} (slot 0..35 the main inventory, 36..39 the armour),
 * {@code hrain i:tick i:on} (raining for 20000 ticks or not), {@code hfire i:tick i:seconds}, {@code hkill i:tick} (OUT_OF_WORLD 100) and, before each tick,
 * {@code lstate i:tick i:hurtTime i:hurtTimer i:attackTime i:fire i:air i:invulnerable} of the current body.
 */
final class ScenarioSurvival2 extends Scenario {
    static final int DEPTH = 12;

    boolean enbt() {
        return false;
    }

    ServerPlayerEntity last;
    int base, life, deadAt = -1;
    int px, py, pz;
    boolean falling, walking;
    double fx, fy, fz, fvy, floorTop, wx;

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

    void stage(Ctx c, ServerPlayerEntity p, int r) {
        stage(c, p, r, 1);
    }

    void stage(Ctx c, ServerPlayerEntity p, int r, int floor) {
        px = MathHelper.floor(p.x);
        py = MathHelper.floor(p.y);
        pz = MathHelper.floor(p.z);
        fill(c, px - r, py - 1, pz - r, px + r, py - 1, pz + r, floor, 0);
        fill(c, px - r, py, pz - r, px + r, py + 4, pz + r, 0, 0);
    }

    void health(Ctx c, ServerPlayerEntity p, float v) {
        p.setHealth(v);
        c.lines.add("hhealth i:" + c.i + " f:" + f(v));
    }

    void difficulty(Ctx c, int v) {
        c.world.difficulty = v;
        c.lines.add("hdiff i:" + c.i + " i:" + v);
    }

    /** Armour (slot 0..3 of the armour array: boots .. helmet) or an inventory slot. */
    void item(Ctx c, ServerPlayerEntity p, int slot, int id, int size, int meta) {
        ItemStack st = new ItemStack(id, size, meta);
        if (slot >= 36) p.inventory.armor[slot - 36] = st;
        else p.inventory.items[slot] = st;
        c.lines.add("hitem i:" + c.i + " i:" + slot + " i:" + id + " i:" + size + " i:" + meta);
    }

    void rain(Ctx c, boolean on) {
        c.world.getData().setRaining(on);
        c.world.getData().setRainTime(20000);
        c.lines.add("hrain i:" + c.i + " i:" + (on ? 1 : 0));
    }

    void fire(Ctx c, ServerPlayerEntity p, int seconds) {
        p.setOnFireFor(seconds);
        c.lines.add("hfire i:" + c.i + " i:" + seconds);
    }

    net.minecraft.entity.living.mob.MobEntity mob(Ctx c, int kind, int bx, int by, int bz) {
        net.minecraft.entity.living.mob.MobEntity m = (net.minecraft.entity.living.mob.MobEntity) net.minecraft.entity.Entities.create(kind, c.world);
        m.setPositionAndAngles(bx + 0.5, by, bz + 0.5, 0.0F, 0.0F);
        c.lines.add("hmob i:" + c.i + " i:" + kind + " d:" + d(bx + 0.5) + " d:" + d((double) by) + " d:" + d(bz + 0.5) + " f:" + f(0.0F));
        return m;
    }

    void clearMobs(Ctx c) {
        java.util.List<net.minecraft.entity.Entity> gone = new java.util.ArrayList<net.minecraft.entity.Entity>();
        for (Object o : c.world.entities) {
            if (o instanceof net.minecraft.entity.living.mob.MobEntity || o instanceof net.minecraft.entity.ItemEntity) gone.add((net.minecraft.entity.Entity) o);
        }
        for (net.minecraft.entity.Entity e : gone) e.remove();
        c.lines.add("hclear i:" + c.i);
    }

    /** A shaft under the player (floor DEPTH down, or none for the void) and a client falling down it. */
    void startFall(Ctx c, ServerPlayerEntity p, boolean floor) {
        if (floor) {
            fill(c, px, py - DEPTH, pz, px, py - 1, pz, 0, 0);
            fill(c, px, py - DEPTH - 1, pz, px, py - DEPTH - 1, pz, 1, 0);
            floorTop = py - DEPTH;
        } else {
            fill(c, px, 0, pz, px, py - 1, pz, 0, 0);
            floorTop = -1.0E9;
        }
        falling = true;
        fx = p.x;
        fy = p.y;
        fz = p.z;
        fvy = 0.0;
    }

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

    /** A client walking east a quarter of a block a tick. */
    void walkStep(Ctx c, ServerPlayerEntity p) throws Exception {
        wx += 0.25;
        PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(wx, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
    }

    void useAir(Ctx c, int id) throws Exception {
        ItemStack s = cur(c).inventory.items[cur(c).inventory.selectedSlot];
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, id, 1, s == null ? 0 : s.getMetadata(), 0.0F, 0.0F, 0.0F));
    }

    void before(Ctx c) throws Exception {
        ServerPlayerEntity p = cur(c);
        java.lang.reflect.Field hm = Names.field(net.minecraft.entity.living.player.PlayerEntity.class, "hungerManager");
        hm.setAccessible(true);
        net.minecraft.entity.living.player.HungerManager hunger = (net.minecraft.entity.living.player.HungerManager) hm.get(p);
        java.lang.reflect.Field exf = Names.field(net.minecraft.entity.living.player.HungerManager.class, "exhaustion");
        exf.setAccessible(true);
        java.lang.reflect.Field flf = Names.field(net.minecraft.entity.living.player.HungerManager.class, "foodLevel");
        flf.setAccessible(true);
        c.lines.add("hstate i:" + c.i + " d:" + d(p.x) + " d:" + d(p.y) + " d:" + d(p.z) + " d:" + d(p.velocityX) + " d:" + d(p.velocityY) + " d:" + d(p.velocityZ)
                + " f:" + f(p.getHealth()) + " i:" + flf.getInt(hunger) + " f:" + f(exf.getFloat(hunger)) + " f:" + f(p.fallDistance) + " z:" + (p.onGround ? 1 : 0));
        java.lang.reflect.Field fire = Names.field(net.minecraft.entity.Entity.class, "onFireTimer");
        fire.setAccessible(true);
        c.lines.add("lstate i:" + c.i + " i:" + p.damagedTime + " i:" + p.damagedTimer + " i:" + p.attackTimer + " i:" + fire.getInt(p) + " i:" + p.getBreath() + " i:" + p.invulnerableTimer);
        if (c.i == 1) {
            last = p;
            base = 0;
        } else if (p != last) {
            last = p;
            base = c.i;
            life++;
            deadAt = -1;
            falling = false;
            walking = false;
        }
        if (c.i > 1 && !teleported(c.conn.listener)) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
        }
        if (p.getHealth() <= 0.0F) {
            falling = false;
            walking = false;
        }
        if (falling) {
            fallStep(c, p);
        } else if (walking) {
            walkStep(c, p);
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
        if (t == 1 && life > 0) clearMobs(c);
        switch (life) {
            case 0:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    item(c, p, 38, 307, 1, 0);
                    item(c, p, 39, 298, 1, 0);
                }
                if (t == 41) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 62) health(c, p, 2.2F);
                if (t == 140) health(c, p, 1.0F);
                break;
            case 1:
                if (t == 2) stage(c, p, 8);
                if (t == 3) {
                    item(c, p, 37, 308, 1, 0);
                    item(c, p, 36, 313, 1, 0);
                }
                if (t == 30) {
                    net.minecraft.entity.living.mob.MobEntity m = mob(c, 51, px - 3, py, pz);
                    m.setEquipment(0, new ItemStack(261, 1, 0));
                    c.lines.add("hequip i:" + c.i + " i:0 i:261");
                    c.world.addEntity(m);
                }
                if (t == 55) health(c, p, 12.0F);
                if (t == 140) health(c, p, 1.0F);
                break;
            case 2:
                if (t == 2) stage(c, p, 3, 49);
                if (t == 3) {
                    item(c, p, 38, 307, 1, 0);
                    item(c, p, 36, 301, 1, 0);
                    c.world.addEntity(new net.minecraft.entity.PrimedTntEntity(c.world, p.x + 3.0, p.y, p.z, null));
                    c.lines.add("htnt i:" + c.i + " d:" + d(p.x + 3.0) + " d:" + d(p.y) + " d:" + d(p.z));
                }
                if (t == 95) health(c, p, 7.0F);
                if (t == 97) startFall(c, p, true);
                break;
            case 3:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    item(c, p, 38, 307, 1, 240);
                    item(c, p, 39, 298, 1, 55);
                    item(c, p, 36, 305, 1, 0);
                }
                if (t == 40) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 50) health(c, p, 5.5F);
                if (t == 140) health(c, p, 1.0F);
                break;
            case 4:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    item(c, p, 0, 306, 1, 0);
                    item(c, p, 1, 307, 1, 0);
                    item(c, p, 2, 306, 1, 0);
                }
                if (t == 5) useAir(c, 306);
                if (t == 8) selectSlot(c, 2);
                if (t == 10) useAir(c, 306);
                if (t == 13) selectSlot(c, 1);
                if (t == 15) useAir(c, 307);
                if (t == 40) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 55) health(c, p, 1.0F);
                break;
            case 5:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    item(c, p, 0, 267, 1, 0);
                    item(c, p, 38, 299, 1, 0);
                }
                if (t == 5) useAir(c, 267);
                if (t == 29) health(c, p, 8.0F);
                if (t == 30) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 80) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(5, 0, 0, 0, 0));
                if (t == 130) health(c, p, 1.0F);
                break;
            case 6:
                if (t == 2) stage(c, p, 3);
                if (t == 3) {
                    health(c, p, 3.0F);
                    fill(c, px, py, pz, px, py + 1, pz, 1, 0);
                }
                break;
            case 7:
                if (t == 2) stage(c, p, 3);
                if (t == 3) health(c, p, 8.0F);
                if (t == 5) startFall(c, p, false);
                break;
            case 8:
                if (t == 2) stage(c, p, 3);
                if (t == 3) health(c, p, 8.0F);
                if (t == 5) {
                    startFall(c, p, true);
                    fill(c, px, py - DEPTH, pz, px, py - DEPTH, pz, 65, 3);
                    fill(c, px, py - DEPTH, pz - 1, px, py - DEPTH, pz - 1, 1, 0);
                }
                break;
            case 9:
                if (t == 2) stage(c, p, 3);
                if (t == 3) fill(c, px + 1, py, pz, px + 1, py, pz, 9, 0);
                if (t == 62) fire(c, p, 3);
                // raining: set on fire with a move in the same tick (the move comes after the entity tick: wet, burning,
                // the fizz)
                if (t == 100) rain(c, true);
                if (t == 122) {
                    fire(c, p, 10);
                    PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(p.x, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                }
                // into the water (four steps), and only then on fire with a move in the same tick (the entity tick has put
                // the fire out by then: no fizz)
                if (t == 135) {
                    wx = p.x;
                    walking = true;
                }
                if (t == 139) walking = false;
                if (t == 145) {
                    fire(c, p, 10);
                    PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(wx, p.y, p.y + 1.62, p.z, p.yaw, p.pitch, true));
                }
                if (t == 158) rain(c, false);
                if (t == 160) {
                    c.lines.add("hkill i:" + c.i);
                    p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                }
                break;
            case 10:
                if (t == 2) stage(c, p, 3);
                if (t == 40) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 80) clearMobs(c);
                if (t == 81) health(c, p, 6.0F);
                if (t == 83) startFall(c, p, true);
                break;
            case 11:
                if (t == 2) stage(c, p, 3);
                if (t == 40) c.world.addEntity(mob(c, 54, px + 2, py, pz));
                if (t == 80) clearMobs(c);
                if (t == 166) health(c, p, 6.0F);
                if (t == 168) startFall(c, p, true);
                break;
            case 12:
                if (t == 2) stage(c, p, 3);
                if (t == 62) fire(c, p, 1);
                if (t == 166) health(c, p, 6.0F);
                if (t == 168) startFall(c, p, true);
                break;
            case 13:
                if (t == 2) {
                    stage(c, p, 3, 49);
                    fill(c, px + 1, py, pz, px + 1, py, pz, 26, 0);
                    fill(c, px + 1, py, pz + 1, px + 1, py, pz + 1, 26, 8);
                }
                if (t == 5) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(px + 1, py, pz + 1, 1, -1, 0, 0, 0.5F, 0.5F, 0.5F));
                // (a zombie next to the bed: it does not find a way to the sleeper)
                if (t == 20) c.world.addEntity(mob(c, 54, px + 2, py, pz + 1));
                if (t == 29) clearMobs(c);
                if (t == 30) {
                    c.world.addEntity(new net.minecraft.entity.PrimedTntEntity(c.world, px + 4.5, py, pz + 0.5, null));
                    c.lines.add("htnt i:" + c.i + " d:" + d(px + 4.5) + " d:" + d((double) py) + " d:" + d(pz + 0.5));
                }
                if (t == 125) {
                    c.lines.add("hkill i:" + c.i);
                    p.takeDamage(net.minecraft.entity.damage.DamageSource.OUT_OF_WORLD, 100.0F);
                }
                break;
            default:
                break;
        }
    }
}
