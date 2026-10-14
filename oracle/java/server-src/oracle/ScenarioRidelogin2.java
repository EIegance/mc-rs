package oracle;

/**
 * Variant "ridelogin2" (D199): {@code World.addEntity} and an unloaded chunk. 400 blocks east of the player nothing is loaded:
 * at 10 a boat is added there and refused; at 12 another boat with {@code teleporting} set (as {@code PlayerManager.onLogin}
 * sets it on a saved vehicle) is added, and the chunk is generated for it; at 14 a rideable minecart, also {@code teleporting},
 * 400 blocks to the north; at 16 a boat that is not teleporting is added in the east chunk again, now loaded: accepted
 * ({@code addfar i:tick d:x d:y d:z i:teleporting i:result}). The entities stay where they are. A second player joins at 40.
 */
final class ScenarioRidelogin2 extends Scenario {
    void add(Ctx c, int tick, boolean cart, double dx, double dz, boolean teleporting) {
        if (c.i != tick) return;
        double x = Math.floor(c.p.x) + dx, y = Math.floor(c.p.y) + 30, z = Math.floor(c.p.z) + dz;
        net.minecraft.entity.Entity e = cart
                ? new net.minecraft.entity.vehicle.RideableMinecartEntity(c.world, x, y, z)
                : new net.minecraft.entity.vehicle.BoatEntity(c.world, x, y, z);
        e.teleporting = teleporting;
        boolean ok = c.world.addEntity(e);
        c.lines.add("addfar i:" + tick + " d:" + ScenarioPvp.hex(x) + " d:" + ScenarioPvp.hex(y) + " d:" + ScenarioPvp.hex(z)
                + " i:" + (cart ? 1 : 0) + " i:" + (teleporting ? 1 : 0) + " i:" + (ok ? 1 : 0));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        add(c, 10, false, 400.5, 0.5, false);
        add(c, 12, false, 400.5, 0.5, true);
        add(c, 14, true, 0.5, -400.5, true);
        add(c, 16, false, 402.5, 0.5, false);
    }
}
