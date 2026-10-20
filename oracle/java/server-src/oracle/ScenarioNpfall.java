package oracle;

import net.minecraft.entity.Entities;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "npfall" (NP4b): does an animal's fall damage reset its love, as {@code AnimalEntity.takeDamage} does ({@code
 * inLoveTimer = 0} after the invulnerability check, and {@code fastMovementCooldown = 60}, {@code walkTarget = null})?
 *
 * <p>Thirty trials, one per station (six per row, a row per animal: cow, pig, sheep, chicken, wolf; a station 12 blocks
 * from the next), each 24 ticks: the player is put at the station's west rim (ptp), the hotbar slot of the animal's food is
 * selected, the animal is made at the bottom of a 3 x 3 pit (feet at the pit floor), a loved trial feeds it (right-click
 * with the food: wheat for cows and sheep, a carrot for pigs, seeds for chickens, raw porkchop for an untamed wolf), it is put
 * up 4, 6 or 10 blocks above the pit floor (setPositionAndAngles: a fall of exactly that distance), and it is removed 22 ticks
 * after the trial's start. A chicken's {@code takeFallDamage} is empty (no damage, no reset); the others take ceil(d - 3).
 *
 * <p>Records: {@code nfplayer i:tick d:x d:y d:z f:yaw f:pitch}, {@code nfmob i:tick i:networkId i:kind d:x d:y d:z f:yaw}
 * (an animal made by its entity id, not initialized, and added), {@code nfmove i:tick i:networkId d:x d:y d:z f:yaw}
 * and {@code nfkill i:tick i:networkId}. The stage (blocks at tick 2, the food at tick 1) is {@link StageBase}'s records.
 */
final class ScenarioNpfall extends StageBase {
    /** cow, pig, sheep, chicken, wolf: the entity ids. */
    static final int[] KINDS = {92, 90, 91, 93, 95};
    /** The food each kind is fed (the hotbar slot of its index holds a stack of 64). */
    static final int[] FOOD = {296, 391, 296, 295, 319};
    static final int[] HEIGHTS = {4, 6, 10};
    static final int FIRST = 4, PERIOD = 24, TRIALS = 30;

    MobEntity cur;
    int curNid;

    static String hex(double v) {
        return Long.toHexString(Double.doubleToRawLongBits(v));
    }

    static String hexf(float v) {
        return Integer.toHexString(Float.floatToRawIntBits(v));
    }

    /** The trial's station: the pit's west corner. */
    int sx(int k) {
        return px + 12 * (k % 6);
    }

    int sz(int k) {
        return pz + 12 * (k / 6);
    }

    void spawn(Ctx c, int kind, double x, double y, double z) {
        MobEntity m = (MobEntity) Entities.create(kind, c.world);
        m.setPositionAndAngles(x, y, z, 0.0F, 0.0F);
        c.world.addEntity(m);
        cur = m;
        curNid = m.networkId;
        c.lines.add("nfmob i:" + c.i + " i:" + m.networkId + " i:" + kind + " d:" + hex(x) + " d:" + hex(y) + " d:" + hex(z) + " f:" + hexf(0.0F));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 1) {
            for (int k = 0; k < KINDS.length; k++) give(c, k, FOOD[k], 64, 0);
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            // the air over the stage, then the stone floor (two deep), then a 3 x 3 pit one block deep at each station
            fill(c, px - 4, py, pz - 4, px + 68, py + 12, pz + 54, 0);
            fill(c, px - 4, py - 2, pz - 4, px + 68, py - 1, pz + 54, 1);
            for (int k = 0; k < TRIALS; k++) fill(c, sx(k), py - 1, sz(k), sx(k) + 2, py - 1, sz(k) + 2, 0);
        }
        for (int k = 0; k < TRIALS; k++) {
            int b = FIRST + PERIOD * k;
            int kind = k / 6;
            int h = HEIGHTS[(k / 2) % 3];
            boolean love = k % 2 == 0;
            double cx = sx(k) + 1.5, cz = sz(k) + 1.5;
            if (c.i == b) {
                double x = sx(k) - 1.5, z = sz(k) + 1.5;
                c.p.setPositionAndAngles(x, py, z, 0.0F, 0.0F);
                c.lines.add("nfplayer i:" + c.i + " d:" + hex(x) + " d:" + hex(py) + " d:" + hex(z) + " f:" + hexf(0.0F) + " f:" + hexf(0.0F));
                selectSlot(c, kind);
            }
            if (c.i == b + 1) spawn(c, KINDS[kind], cx, py - 1, cz);
            if (c.i == b + 2 && love) interact(c, curNid, 0);
            if (c.i == b + 3) {
                double y = py - 1 + h;
                cur.setPositionAndAngles(cx, y, cz, 0.0F, 0.0F);
                c.lines.add("nfmove i:" + c.i + " i:" + curNid + " d:" + hex(cx) + " d:" + hex(y) + " d:" + hex(cz) + " f:" + hexf(0.0F));
            }
            if (c.i == b + PERIOD - 2) {
                cur.remove();
                c.lines.add("nfkill i:" + c.i + " i:" + curNid);
            }
        }
    }

    boolean secondPlayer() {
        return false;
    }
}
