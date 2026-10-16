package oracle;

import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "eggbaby" (B1): a spawn egg in hand, right-clicked on a mob (PassiveEntity.interactMob, on the server). On a passive
 * mob whose class the egg's type is assignable from (a pig egg on a pig; a cow egg on a cow or a mooshroom, MooshroomEntity
 * extends CowEntity) the child is made by makeChild (a sheep's colour, a horse's variant and stats from its Random, a
 * villager's profession), set to -24000 (a baby), placed at the parent and added; the egg's display name names the child; the
 * egg is used up in survival (the slot cleared at zero) and kept in creative. A mismatched egg (a pig egg on a cow, a chicken
 * egg on a pig, a bat egg on a bat) does nothing. The stage is a flat floor: a pig, a sheep, a cow, a mooshroom, a villager, a
 * horse, a bat, a chicken, a wolf and an ocelot (placed by D157, recorded as {@code mobat}). Eggs are given at 3 (survival), creative at 65, the last three at 76. 90 ticks.
 */
final class ScenarioEggbaby extends StageMode {
    int px, py, pz;
    final int[] ids = new int[10];
    final java.util.Set<Integer> hashed = new java.util.HashSet<Integer>();

    void before(Ctx c) throws Exception {
        standStill(c);
        // the identity hashes of the horses' jump strength attributes (D167: a horse's own, and a foal's)
        D167.hashes(c, hashed);
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            PotionUtil.fill(c, px - 7, py, pz - 7, px + 7, py + 4, pz + 7, 0, 0);
            PotionUtil.fill(c, px - 7, py - 1, pz - 7, px + 7, py - 1, pz + 7, 1, 0);
            ids[0] = D157.place(c, 90, px + 2.5, py, pz + 0.5, 90.0F).networkId;
            ids[1] = D157.place(c, 91, px + 2.5, py, pz - 2.5, 90.0F).networkId;
            ids[2] = D157.place(c, 92, px - 2.5, py, pz - 1.5, 270.0F).networkId;
            ids[3] = D157.place(c, 96, px - 2.5, py, pz - 3.5, 270.0F).networkId;
            ids[4] = D157.place(c, 120, px - 2.5, py, pz + 1.5, 270.0F).networkId;
            ids[5] = D157.place(c, 100, px + 0.5, py, pz + 3.5, 180.0F).networkId;
            ids[6] = D157.place(c, 65, px - 0.5, py + 2, pz + 3.5, 0.0F).networkId;
            ids[7] = D157.place(c, 93, px + 4.5, py, pz - 0.5, 90.0F).networkId;
            ids[8] = D157.place(c, 95, px + 4.5, py, pz + 2.5, 90.0F).networkId;
            ids[9] = D157.place(c, 98, px - 4.5, py, pz + 3.5, 270.0F).networkId;
            giveNamedAt(3, 1, 383, 1, 91, "Woolly");
            giveNamedAt(3, 7, 383, 1, 92, "");
        }
        runNamedGives(c);
        if (c.i == 3) {
            give(c, 0, 383, 2, 90);
            give(c, 2, 383, 1, 92);
            give(c, 3, 383, 1, 120);
            give(c, 4, 383, 1, 100);
            give(c, 5, 383, 1, 90);
            give(c, 6, 383, 1, 93);
            give(c, 8, 383, 1, 65);
        }
        // survival: two pig eggs on the first pig (the stack down to one, then used up)
        if (c.i == 6) selectSlot(c, 0);
        if (c.i == 8) interact(c, ids[0], 0);
        if (c.i == 12) selectSlot(c, 0);
        if (c.i == 14) interact(c, ids[0], 0);
        // a named sheep egg: a lamb named "Woolly"
        if (c.i == 16) selectSlot(c, 1);
        if (c.i == 18) interact(c, ids[1], 0);
        // a cow egg on a mooshroom: a mooshroom baby
        if (c.i == 22) selectSlot(c, 2);
        if (c.i == 24) interact(c, ids[3], 0);
        // a villager egg on a villager
        if (c.i == 28) selectSlot(c, 3);
        if (c.i == 30) interact(c, ids[4], 0);
        // a horse egg on a horse: a foal (the egg used up)
        if (c.i == 34) selectSlot(c, 4);
        if (c.i == 36) interact(c, ids[5], 0);
        // a pig egg on a cow, a chicken egg on a pig: nothing
        if (c.i == 40) selectSlot(c, 5);
        if (c.i == 42) interact(c, ids[2], 0);
        if (c.i == 46) selectSlot(c, 6);
        if (c.i == 48) interact(c, ids[0], 0);
        // a cow egg named "" on a cow: a calf with the empty name
        if (c.i == 52) selectSlot(c, 7);
        if (c.i == 54) interact(c, ids[2], 0);
        // a bat egg on a bat: nothing
        if (c.i == 58) selectSlot(c, 8);
        if (c.i == 60) interact(c, ids[6], 0);
        // creative: a stack of three pig eggs, never used up
        if (c.i == 64) gameMode(c, 1);
        if (c.i == 65) give(c, 0, 383, 3, 90);
        if (c.i == 66) selectSlot(c, 0);
        if (c.i == 68) interact(c, ids[0], 0);
        if (c.i == 72) interact(c, ids[0], 0);
        // the egg of the mob's own kind: a chicken on a chicken, an ocelot egg on an ocelot, a wolf egg on a wolf (untamed)
        if (c.i == 76) {
            give(c, 3, 383, 1, 98);
            give(c, 4, 383, 1, 95);
        }
        if (c.i == 78) selectSlot(c, 6);
        if (c.i == 80) interact(c, ids[7], 0);
        if (c.i == 82) selectSlot(c, 4);
        if (c.i == 84) interact(c, ids[8], 0);
        if (c.i == 86) selectSlot(c, 3);
        if (c.i == 88) interact(c, ids[9], 0);
    }
}
