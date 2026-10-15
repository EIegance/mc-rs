package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "silverfish" (D172): infested blocks and silverfish. Normal difficulty, day, a stone platform (cleared above)
 * round the player with two rows of infested stone / cobblestone / stone bricks (metadata 0 / 1 / 2) and a wall of stone
 * blocks behind them. The survival player mines three infested blocks of the near row with the bare hand (16 ticks: a
 * silverfish comes out of each, {@code InfestedBlock.onBroken}); the silverfish see the player within 8 and bite him; from
 * 40 the player hits the nearest silverfish within reach every 8 ticks: the hit one calls for help (20 ticks later it breaks
 * the infested blocks within 10 x 5 x 10 of it, each a new silverfish, until a coin flip says stop) and silverfish without
 * a target hide in the stone next to them. 360 ticks.
 */
final class ScenarioSilverfish extends Scenario {
    int px, py, pz;

    /** (the silverfish alive at the end are what the NBT round trip dumps: the per-tick NBT hash re-rolls the course, and they are gone) */
    boolean enbt() {
        return false;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 360) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.monster.SilverfishEntity.class);
        if (c.i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 10, py, pz - 10, px + 10, py + 4, pz + 10, 0, 0);
            D172.fill(c, px - 10, py - 1, pz - 10, px + 10, py - 1, pz + 10, 1, 0);
            for (int k = -3; k <= 3; k++) {
                D172.fill(c, px + k, py, pz + 2, px + k, py, pz + 2, 97, Math.floorMod(k, 3));
                D172.fill(c, px + k, py, pz + 4, px + k, py, pz + 4, 97, Math.floorMod(k + 1, 3));
            }
            // an iron sword: two blows kill a silverfish
            c.p.inventory.items[0] = new net.minecraft.item.ItemStack(267, 1, 0);
            c.lines.add("aitem i:2 i:0 i:267 i:-1 i:0");
            // Resistance V: the bites do no damage (everything else happens)
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            D172.fill(c, px - 3, py, pz + 7, px + 3, py + 2, pz + 7, 1, 0);
            D172.fill(c, px - 3, py, pz + 8, px, py + 2, pz + 8, 4, 0);
            D172.fill(c, px + 1, py, pz + 8, px + 3, py + 2, pz + 8, 98, 0);
        }
        // two silverfish far from the player (more than 8 blocks): no target, they hide in the stone floor
        if (c.i == 4) {
            D172.make(c, 60, px + 9.5, py, pz - 8.5, 0.0F, 2, true);
            D172.make(c, 60, px - 9.5, py, pz - 7.5, 90.0F, 2, true);
        }
        // the infested blocks take 16 ticks by hand (hardness 0.75): start, finish
        if (c.i == 10) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px, py, pz + 2, 1));
        if (c.i == 28) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, px, py, pz + 2, 1));
        if (c.i == 30) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px + 1, py, pz + 2, 1));
        if (c.i == 48) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, px + 1, py, pz + 2, 1));
        if (c.i == 50) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(0, px - 1, py, pz + 2, 1));
        if (c.i == 68) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(2, px - 1, py, pz + 2, 1));
        if (c.i >= 70 && c.i % 8 == 0) {
            D172.hitNearest(this, c, net.minecraft.entity.living.mob.monster.SilverfishEntity.class, 3.0);
        }
    }
}
