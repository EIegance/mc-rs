package oracle;

import net.minecraft.entity.living.mob.monster.boss.WitherEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "witherfight" (D223, the wither): a wither (summoned whole: 300 health, no invulnerability) against a player in iron armour
 * (healed to full every 8 ticks when it is hurt and was not hurt in the tick before) and a few mobs, at difficulty hard (3), in a stone arena (15 x 10 x 13). The player
 * draws a bow at the wither at 25 (full health: the arrow hurts it and starts its block breaking), the wither is set to 150 health at 70
 * (half: arrows bounce off it) and the player shoots three more arrows (100, 130, 160); the sword hits whenever the wither is within
 * reach (the wither is put next to the player now and then, {@code wmove}) from 60 to 100 and from 215 on, when it is set to 40 health
 * at 210 and finally killed (nether star, experience, the death sound). Charged skulls come at hard difficulty after enough
 * cooldowns; the mobs are a zombie, a skeleton (undead: ignored), sheep, a cow, a pig, a villager, a spider
 * and a bat (no creeper: its blast on the wither would make it the wither's `getLastAttacker()` through the damage tracker, which the port does not model). The static Item.random is pinned. No second player.
 */
final class ScenarioWitherfight extends WitherBase {
    boolean secondPlayer() {
        return false;
    }

    int last = -100;
    float lastHealth = 20.0F;

    void shoot(Ctx c, WitherEntity w, int start) throws Exception {
        int i = c.i;
        if (i == start) selectSlot(c, 0);
        if (i == start + 2 && w != null) {
            ScenarioBow.aim(c, w);
            ScenarioBow.useBow(c);
        }
        if (i == start + 22 && w != null) {
            ScenarioBow.aim(c, w);
            ScenarioBow.release(c);
        }
        if (i == start + 24) selectSlot(c, 1);
    }

    boolean near(Ctx c, WitherEntity w) {
        double dx = w.x - c.p.x, dy = w.y - c.p.y, dz = w.z - c.p.z;
        return dx * dx + dy * dy + dz * dz < 20.0;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            difficulty(c, 3);
            PotionUtil.pinItemRandom(c, 224);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            arena(c);
            // bedrock under the player: the fake client never moves, and the server kicks a player that floats for 80 moves (and its block
            // breaking and the charged skulls would take the stone floor away)
            put(c, px, py - 1, pz, 7, 0);
            // blocks round the spot the wither is put at (px, pz + 2): the ones its block breaking takes and the ones it spares
            put(c, px - 1, py + 1, pz + 1, 5, 0);
            put(c, px + 1, py, pz + 3, 20, 0);
            put(c, px, py + 2, pz + 3, 7, 0);
            put(c, px - 1, py + 3, pz + 2, 49, 0);
            put(c, px + 1, py + 3, pz + 1, 120, 0);
            put(c, px + 1, py + 2, pz + 2, 13, 0);
            put(c, px - 1, py, pz + 3, 54, 0);
            put(c, px - 1, py, pz + 1, 58, 0);
            put(c, px + 1, py + 1, pz + 3, 46, 0);
            giveAt(2, 0, 261, 1, 0);
            // a diamond sword with Smite III and Knockback I (the wither is undead)
            give(c, 1, 276, 1, 0, 17, 3, 19, 1);
            giveAt(2, 8, 262, 64, 0);
        }
        if (i == 3) {
            armor(c, 0, 309);
            armor(c, 1, 308);
            armor(c, 2, 307);
            armor(c, 3, 306);
        }
        runGives(c);
        if (i < 4) return;
        if (i == 4) {
            mob(c, 54, px - 6.5, py, pz + 1.5, 0.0F);
            mob(c, 51, px + 6.5, py, pz + 7.5, 90.0F);
            mob(c, 91, px - 5.5, py, pz + 7.5, 10.0F);
            mob(c, 91, px + 5.5, py, pz + 2.5, 100.0F);
            mob(c, 92, px - 3.5, py, pz + 8.5, 200.0F);
            mob(c, 90, px + 6.5, py, pz + 5.5, 300.0F);
            mob(c, 120, px - 6.5, py, pz + 5.5, 45.0F);
            mob(c, 52, px - 2.5, py, pz + 8.5, 0.0F);
            mob(c, 65, px + 3.5, py + 4.0, pz + 7.5, 0.0F);
        }
        if (i == 5) summon(c, px + 0.5, py + 1.0, pz + 4.5, 0.0F, false);
        WitherEntity w = wither(c, 0);
        // (a health that went down and up between two sends of the entity metadata would leave the data entry dirty, which the tracker of
        // the port does not model: it is only healed when it did not change during the last tick)
        float hp = c.p.getHealth();
        boolean changed = hp != lastHealth;
        lastHealth = hp;
        if (i > 5 && i % 8 == 7 && !changed && hp < 20.0F && hp > 0.0F) PotionUtil.setHealth(c, 20.0F);
        if (w == null || w.removed || w.getHealth() <= 0.0F) return;
        // the wither put next to the player now and then
        if (i == 58 || i == 77 || i == 96 || (i % 30 == 12 && i >= 205)) move(c, w, px + 0.5, py, pz + 2.5, 180.0F);
        if (i == 70) health(c, w, 150.0F);
        if (i == 210) health(c, w, 40.0F);
        runPlan(c);
        // the saved NBT of the wither (the state after the previous tick) and of a skull in flight
        if (i == 31 || i == 121 || i == 201) nbt(c, w, i - 1);
        if (i == 61 || i == 131) {
            for (Object o : c.world.entities) {
                if (o instanceof net.minecraft.entity.projectile.WitherSkullEntity && !((net.minecraft.entity.Entity) o).removed) {
                    nbt(c, (net.minecraft.entity.Entity) o, i - 1);
                    break;
                }
            }
        }
        shoot(c, w, 25);
        shoot(c, w, 100);
        shoot(c, w, 130);
        shoot(c, w, 160);
        // three hits 19 ticks apart (the block breaking countdown of a hit that comes when it stands at 1), then one every 11 ticks
        boolean melee = i == 60 || i == 79 || i == 98 || (i >= 215 && i - last >= 11);
        if (i == 59 || i == 214) selectSlot(c, 1);
        if (melee && near(c, w)) {
            interact(c, w.networkId, 1);
            last = i;
        }
    }
}
