package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * S5 (G13): Respiration, Water Breathing and Aqua Affinity. Normal difficulty, a sealed stone room (interior 13 x 4 x 13) filled with still
 * water, the player standing in it (his eyes under water); a second player joins at 40 and drowns slowly (nothing worn). Phases of 130
 * ticks, each starting with the player's air set to 3 (so that the air runs out at once, and again every 20 ticks for a player without
 * Respiration; {@code pbreath}), his health reset now and then:
 * <ul>
 * <li>0 nothing worn, 1 / 2 / 3 an iron helmet with Respiration I / II / III, 4 iron boots with Respiration II (any worn piece counts),
 * 5 Respiration III and Water Breathing for 70 ticks (the air stays where it was);</li>
 * <li>four cows in the water from tick 5 (Respiration III on the helmet, I on the boots, II on the stick in the hand, none): their air runs out as slowly as the pieces say;</li>
 * <li>then Aqua Affinity: a block of dirt is dug under water (start, a finish after 14 ticks: refused without Aqua Affinity, another try that
 * ends after 60: accepted) and with an Aqua Affinity helmet (the 14-tick finish is accepted).</li>
 * </ul>
 * Records besides D172's ({@code wfill}, {@code effect}, {@code health}, {@code p2health}): {@code pbreath i:tick i:air}, {@code armor i:tick i:slot
 * i:id i:n (i:ench i:level){n}} (id 0: removed), {@code putlate i:tick i:x i:y i:z i:id i:meta}.
 */
final class ScenarioRespiration extends Scenario {
    static final int PHASE = 130;
    static final int T0 = 4;
    int px, py, pz;
    int dirtOne;

    void armor(Ctx c, int slot, int id, int... ench) {
        if (id == 0) {
            c.p.inventory.armor[slot] = null;
            c.lines.add("armor i:" + c.i + " i:" + slot + " i:0 i:0");
            return;
        }
        ItemStack s = new ItemStack(id, 1, 0);
        StringBuilder sb = new StringBuilder("armor i:" + c.i + " i:" + slot + " i:" + id + " i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        c.p.inventory.armor[slot] = s;
        c.lines.add(sb.toString());
    }

    void breath(Ctx c, int air) {
        c.p.setBreath(air);
        c.lines.add("pbreath i:" + c.i + " i:" + air);
    }

    void put(Ctx c, int x, int y, int z, int id) {
        c.world.setBlockWithMetadata(x, y, z, id, 0, 2);
        c.lines.add("putlate i:" + c.i + " i:" + x + " i:" + y + " i:" + z + " i:" + id + " i:0");
    }

    void hand(Ctx c, int action, int x, int y, int z) throws Exception {
        PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.hand(action, x, y, z, 1));
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            PotionUtil.pinItemRandom(c, 642L);
            D197.pinEnchantRandom(c, 6421L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 9, 0);
        }
        if (i == 5) {
            // four cows in the water: Respiration III on the helmet, Respiration I on the boots, nothing (their air drops from the start)
            D197.mob(c, 92, px + 3.5, py, pz - 2.5, 0.0F, D197.piece(4, 306, 0).e(5, 3));
            D197.mob(c, 92, px - 3.5, py, pz - 2.5, 0.0F, D197.piece(1, 309, 0).e(5, 1));
            D197.mob(c, 92, px, py, pz - 3.5, 0.0F);
            // (a mob's getEquipment() includes the hand)
            D197.mob(c, 92, px + 3.5, py, pz + 2.5, 0.0F, D197.piece(0, 280, 0).e(5, 2));
        }
        int k = (i - T0) / PHASE;
        int d = (i - T0) % PHASE;
        if (i >= T0 && k < 6 && d == 0) {
            breath(c, 3);
            if (k == 0) armor(c, 3, 0);
            if (k == 1) armor(c, 3, 306, 5, 1);
            if (k == 2) armor(c, 3, 306, 5, 2);
            if (k == 3) armor(c, 3, 306, 5, 3);
            if (k == 4) {
                armor(c, 3, 0);
                armor(c, 0, 309, 5, 2);
            }
            if (k == 5) {
                armor(c, 0, 0);
                armor(c, 3, 306, 5, 3);
                c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(13, 70, 0));
                c.lines.add("effect i:" + i + " i:13 i:70 i:0");
            }
        }
        // the dirt: dug under water without and with Aqua Affinity
        int m = T0 + 6 * PHASE;
        if (i == m) {
            armor(c, 3, 0);
            put(c, px + 1, py, pz, 3);
            put(c, px, py, pz + 1, 3);
        }
        if (i == m + 2) hand(c, 0, px + 1, py, pz);
        if (i == m + 16) hand(c, 2, px + 1, py, pz);
        if (i == m + 24) hand(c, 0, px + 1, py, pz);
        if (i == m + 84) hand(c, 2, px + 1, py, pz);
        if (i == m + 90) armor(c, 3, 298, 6, 1);
        if (i == m + 92) hand(c, 0, px, py, pz + 1);
        if (i == m + 106) hand(c, 2, px, py, pz + 1);
        // the health of both players now and then (not right after a blow)
        if (i >= 10 && i % 10 == 0 && c.p.getHealth() <= 12.0F && c.p.invulnerableTimer < 18) PotionUtil.setHealth(c, 20.0F);
        net.minecraft.entity.living.player.PlayerEntity p2 = ScenarioPvp.second(c);
        if (p2 != null && i % 10 == 5 && p2.getHealth() <= 12.0F && p2.invulnerableTimer < 18) {
            p2.setHealth(20.0F);
            c.lines.add("p2health i:" + i + " f:" + Integer.toHexString(Float.floatToRawIntBits(20.0F)));
        }
    }

    static int ticks() {
        return T0 + 6 * PHASE + 130;
    }
}
