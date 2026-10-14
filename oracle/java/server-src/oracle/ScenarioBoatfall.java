package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.vehicle.BoatEntity;
import net.minecraft.entity.living.mob.MobEntity;

/**
 * Variant "boatfall" (D201): a ridden boat that lands after a fall ({@code Entity.checkFallDamage} ->
 * {@code takeFallDamage}: a vehicle passes the distance to its rider, {@code LivingEntity.takeFallDamage}: the fall sound,
 * FALL damage of {@code ceil(distance - 3)}, the landing block's step sound; a creeper rider feeds its fuse). 1.6.4's boat has no
 * fall of its own, so a boat does not break from a high fall (only from a hit at speed).
 *
 * <p>At 2, under a stone roof (so the zombies do not burn) over a stone floor: a zombie from 12 blocks into a pool two deep,
 * a zombie from 8 blocks, a pig from 5, a zombie from 40 (dies) and a creeper from 10 on land ({@code fallboat i:tick d:x
 * d:y d:z i:kind}: the boat added, then the mob added and made to ride it). The second player, a survival player, logs in at
 * 40 riding a boat 12 blocks up ({@code playerdat}, as in {@link ScenarioRidelogin}), falls and lands on the floor. The static
 * {@code Item.random} is pinned at tick 1.
 */
final class ScenarioBoatfall extends ScenarioRidelogin {
    double vehicleX(Ctx c) {
        return px + 6.5;
    }

    double vehicleY(Ctx c) {
        return py + 12.0 + 0.3;
    }

    double vehicleZ(Ctx c) {
        return pz + 10.5;
    }

    int gameType() {
        return 0;
    }

    boolean thirdLogin() {
        return false;
    }

    void lane(Ctx c, double dz, double height, int kind) {
        double x = px + 6.5, y = py + height + 0.3, z = pz + dz + 0.5;
        BoatEntity boat = new BoatEntity(c.world, x, y, z);
        c.world.addEntity(boat);
        MobEntity m = (MobEntity) Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        m.startRiding(boat);
        c.lines.add("fallboat i:" + c.i + " d:" + ScenarioPvp.hex(x) + " d:" + ScenarioPvp.hex(y) + " d:" + ScenarioPvp.hex(z) + " i:" + kind);
    }

    void stage(Ctx c) {
        // the floor and the air over it up to a roof (x px-4..px+31 so the second player's boat has room to sail)
        fill(c, px - 4, py - 1, pz - 16, px + 31, py - 1, pz + 16, 1);
        fill(c, px - 4, py, pz - 16, px + 31, py + 44, pz + 16, 0);
        fill(c, px + 2, py + 45, pz - 16, px + 10, py + 45, pz + 16, 1);
        // the pool at pz-12: a rim and floor of stone, water two deep inside
        fill(c, px + 3, py - 2, pz - 15, px + 9, py, pz - 9, 1);
        fill(c, px + 4, py - 1, pz - 14, px + 8, py, pz - 10, 9);
        lane(c, -12.0, 12.0, 54);
        lane(c, -6.0, 8.0, 54);
        lane(c, -2.0, 5.0, 90);
        lane(c, 2.0, 40.0, 54);
        lane(c, 6.0, 10.0, 50);
    }
}
