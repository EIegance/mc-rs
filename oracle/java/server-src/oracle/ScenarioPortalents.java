package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.item.ItemStack;
import net.minecraft.world.World;

/**
 * Variant "portalents" (P13): the mob kinds and the cart kinds {@link ScenarioNethertransfer2} and {@link ScenarioNethertransfer3}
 * left out, through a nether portal. As those, the player stands in the Nether away from the portal (the overworld has no player but
 * its portal is lit); from 40 ticks after the arrival, every 10 ticks, one entity is made in the overworld portal's cell: a cow, a
 * sheep, a villager, a wolf, a horse, a bat, a mooshroom, an ocelot, a snow golem, an iron golem, then a chest
 * minecart with two stacks, a TNT minecart, a furnace minecart and a hopper minecart. Each touches the portal in its first tick and
 * changes dimension in the next ({@code Entity.changeDimension}: the old object added to the Nether, placed by the {@code
 * PortalForcer}, a copy made from its NBT, the old one removed; a cart with contents sets {@code dropContents} false first).
 * Recorded as {@code oent i:tick i:kind d:x d:y d:z d:vx d:vy d:vz i:extra} (kinds: the entity ids; extra 1: a chest cart with
 * stacks).
 */
final class ScenarioPortalents extends ScenarioNether {
    static final int[] KINDS = {92, 91, 120, 95, 100, 65, 96, 98, 97, 99, 43, 45, 44, 46};

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    void make(Ctx c, int kind, int extra) {
        double x = cx + 0.5, y = py + 0.1, z = cz + 0.5;
        World w = c.world;
        Entity e;
        switch (kind) {
            case 43: {
                net.minecraft.entity.vehicle.ChestMinecartEntity cart = new net.minecraft.entity.vehicle.ChestMinecartEntity(w, x, y, z);
                if (extra == 1) {
                    cart.setItem(0, new ItemStack(4, 5, 0));
                    cart.setItem(13, new ItemStack(264, 2, 0));
                }
                e = cart;
                break;
            }
            case 44: e = new net.minecraft.entity.vehicle.FurnaceMinecartEntity(w, x, y, z); break;
            case 45: e = new net.minecraft.entity.vehicle.TntMinecartEntity(w, x, y, z); break;
            case 46: e = new net.minecraft.entity.vehicle.HopperMinecartEntity(w, x, y, z); break;
            default:
                e = net.minecraft.entity.Entities.create(kind, w);
                e.setPositionAndAngles(x, y, z, 90.0F, 0.0F);
                break;
        }
        w.addEntity(e);
        c.lines.add("oent i:" + c.i + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " d:" + hex(0.0) + " d:" + hex(0.0) + " d:" + hex(0.0) + " i:" + extra);
    }

    /** The identity hash of the jump strength attribute of every horse added to the Nether, as {@code horsehash i:nid i:hash} (the
     * tracker's attribute HashSet iterates in the order of these hashes; the original object is gone again by the next tick). */
    static final class HorseHashes implements net.minecraft.world.WorldEventListener {
        final java.util.List<String> lines;

        HorseHashes(java.util.List<String> lines) {
            this.lines = lines;
        }

        @Override public void notifyEntityAdded(Entity e) {
            if (!(e instanceof net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity)) return;
            try {
                java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
                f.setAccessible(true);
                lines.add("horsehash i:" + e.networkId + " i:" + System.identityHashCode(((net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity) e).getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) f.get(null))));
            } catch (ReflectiveOperationException ex) {
                throw new RuntimeException(ex);
            }
        }
        @Override public void notifyBlockChanged(int x, int y, int z) {}
        @Override public void notifyLightChanged(int x, int y, int z) {}
        @Override public void notifyRegionChanged(int a, int b, int c, int d, int e, int f) {}
        @Override public void playSound(String n, double x, double y, double z, float v, float p) {}
        @Override public void playSound(net.minecraft.entity.living.player.PlayerEntity s, String n, double x, double y, double z, float v, float p) {}
        @Override public void addParticle(String t, double x, double y, double z, double a, double b, double c) {}
        @Override public void notifyEntityRemoved(Entity e) {}
        @Override public void playRecordMusic(String r, int x, int y, int z) {}
        @Override public void doGlobalEvent(int t, int x, int y, int z, int d) {}
        @Override public void doEvent(net.minecraft.entity.living.player.PlayerEntity s, int t, int x, int y, int z, int d) {}
        @Override public void updateBlockMiningProgress(int id, int x, int y, int z, int p) {}
    }

    void before(Ctx c) throws Exception {
        super.before(c);
        if (c.i == 1) {
            @SuppressWarnings("unchecked")
            java.util.List<Object> listeners = (java.util.List<Object>) Names.field(net.minecraft.world.World.class, "eventListeners").get(c.server.worlds[1]);
            listeners.add(new HorseHashes(c.lines));
        }
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 30) {
            // a floor under the player (else he is kicked for floating after 80 ticks)
            int bx = net.minecraft.util.math.MathHelper.floor(c.p.x), by = net.minecraft.util.math.MathHelper.floor(c.p.y), bz = net.minecraft.util.math.MathHelper.floor(c.p.z);
            nfill(c, bx - 2, by - 1, bz - 2, bx + 2, by - 1, bz + 2, 87);
        }
        if (since >= 40 && (since - 40) % 10 == 0 && (since - 40) / 10 < KINDS.length) {
            int kind = KINDS[(since - 40) / 10];
            make(c, kind, kind == 43 ? 1 : 0);
        }
    }
}
