package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * S5 (G8): the Looting enchantment on the player's sword, one level per variant (ScenarioLooting0 .. ScenarioLooting3, suites
 * worldlooting0 .. worldlooting3). Normal difficulty, a sealed stone room (interior 13 x 4 x 13, as {@link ScenarioFireaspect}), the
 * player with Resistance V holding a diamond sword with Sharpness V and Looting L in slot 0. Every cycle (CYCLES, about 70 ticks) removes
 * what the last one left (every entity but the players: {@code mkill}), places one mob (not initialized: {@code D172.make} mode 2)
 * beside the player and hits it every 12 ticks from the third until it is dead: its drops, equipment, rare drop and experience, the
 * mob's Random after. {@code EnchantmentHelper.RANDOM} and {@code Item.random} are pinned.
 *
 * <p>Records besides D172's ({@code minit}, {@code wfill}, {@code mkill}, {@code mfire}, {@code epin}, {@code m197}):
 * <ul>
 * <li>{@code give i:tick i:slot i:id i:count i:damage i:n (i:enchId i:level){n}}: the sword;</li>
 * <li>{@code mspecial i:tick i:networkId i:code}: 1 a wither skeleton ({@code setType(1)}), 2 / 3 a slime of size 1 / 2, 4 / 5 a magma cube of
 * size 2 / 4 ({@code setSize(int)}), after the mob was added;</li>
 * <li>{@code mdrop i:tick i:networkId i:slot f:chance}: {@code inventoryDropChances[slot]}.</li>
 * </ul>
 */
abstract class LootingBase extends Scenario {
    /** {kind, special, burning seconds, pinned nextInt(200) (-1: none), ticks}. */
    static final int[][] CYCLES = {
        {54, 0, 0, -1, 70}, {51, 0, 0, -1, 70}, {51, 1, 0, -1, 70}, {50, 0, 0, -1, 70}, {52, 0, 0, -1, 70}, {59, 0, 0, -1, 70},
        {57, 0, 0, -1, 70}, {56, 0, 0, -1, 60}, {61, 0, 0, -1, 70}, {55, 2, 0, -1, 70}, {55, 3, 0, -1, 70}, {62, 4, 0, -1, 70},
        {62, 5, 0, -1, 90}, {66, 0, 0, -1, 70}, {58, 0, 0, -1, 100}, {92, 0, 0, -1, 70}, {90, 0, 0, -1, 70}, {91, 0, 0, -1, 70},
        {93, 0, 0, -1, 70}, {94, 0, 0, -1, 70}, {95, 0, 0, -1, 70}, {96, 0, 0, -1, 70}, {99, 0, 0, -1, 130}, {97, 0, 0, -1, 70},
        {100, 0, 0, -1, 90}, {98, 0, 0, -1, 70}, {90, 0, 100, -1, 70}, {92, 0, 100, -1, 70}, {93, 0, 100, -1, 70},
        {54, 0, 0, 5, 70}, {54, 0, 0, 7, 70}, {57, 0, 0, 5, 70}, {51, 1, 0, 5, 70}, {51, 0, 0, 5, 70},
    };
    /** Zombies with equipment (D197.mob pieces: slot, id) and their drop chance. */
    static final int[][] EQUIP = {
        {267, 301, 300, 299, 298, 50}, {272, 305, 304, 303, 302, 30}, {268, 309, 308, 307, 306, 60},
        {276, 317, 316, 315, 314, 40}, {267, 301, 300, 299, 298, 20}, {272, 305, 304, 303, 302, 70},
    };

    /** Animals shot with a bow that has Looting (the player's held stack at the death: the bow). */
    static final int[] ARROW_KINDS = {90, 92, 93, 90};
    static final int ARROW_PERIOD = 80;

    abstract int level();

    int px, py, pz;
    int mob = -1;
    /** The cycle start ticks. */
    int[] start;
    int total;

    LootingBase() {
        int n = CYCLES.length + EQUIP.length + ARROW_KINDS.length;
        start = new int[n + 1];
        int t = 10;
        for (int k = 0; k < n; k++) {
            start[k] = t;
            t += k < CYCLES.length ? CYCLES[k][4] : k < CYCLES.length + EQUIP.length ? 70 : ARROW_PERIOD;
        }
        start[n] = t;
        total = t + 10;
    }

    /** The number of ticks the suite runs. */
    int ticks() {
        return total;
    }

    /** A stack in a hotbar slot, recorded as {@code give i:tick i:slot i:id i:count i:damage i:n (i:enchId i:level){n}}. */
    void give(Ctx c, int slot, int id, int count, int... ench) {
        ItemStack s = new ItemStack(id, count, 0);
        StringBuilder sb = new StringBuilder("give i:" + c.i + " i:" + slot + " i:" + id + " i:" + count + " i:0 i:" + ench.length / 2);
        for (int k = 0; k < ench.length; k += 2) {
            s.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[ench[k]], ench[k + 1]);
            sb.append(" i:").append(ench[k]).append(" i:").append(ench[k + 1]);
        }
        c.p.inventory.items[slot] = s;
        c.lines.add(sb.toString());
    }

    /** Removes every entity but the players. */
    void cleanup(Ctx c) {
        for (Object o : new java.util.ArrayList<Object>(c.world.entities)) {
            Entity e = (Entity) o;
            if (e.removed || e instanceof net.minecraft.entity.living.player.PlayerEntity) continue;
            e.remove();
            c.lines.add("mkill i:" + c.i + " i:" + e.networkId);
        }
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        int i = c.i;
        if (i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
            PotionUtil.pinItemRandom(c, 641L);
            D197.pinEnchantRandom(c, 6411L);
        }
        if (i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 7, py - 1, pz - 7, px + 7, py + 4, pz + 7, 1, 0);
            D172.fill(c, px - 6, py, pz - 6, px + 6, py + 3, pz + 6, 0, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            ItemStack sword = new ItemStack(276, 1, 0);
            sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[16], 5);
            if (level() > 0) sword.addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[21], level());
            c.p.inventory.items[0] = sword;
            c.lines.add("give i:2 i:0 i:276 i:1 i:0 i:" + (level() > 0 ? 2 : 1) + " i:16 i:5" + (level() > 0 ? " i:21 i:" + level() : ""));
        }
        // the cycle of this tick
        for (int k = 0; k < start.length - 1; k++) {
            if (i != start[k]) continue;
            cleanup(c);
            double x = px + 1.5, z = pz - 1.5;
            if (k < CYCLES.length) {
                int[] cy = CYCLES[k];
                MobEntity m = D172.make(c, cy[0], x, py, z, 0.0F, 2, true);
                mob = m.networkId;
                if (cy[0] == 100) D167.hashes(c, new java.util.HashSet<Integer>());
                if (cy[1] == 1) {
                    ((net.minecraft.entity.living.mob.monster.SkeletonEntity) m).setType(1);
                    c.lines.add("mspecial i:" + i + " i:" + mob + " i:1");
                } else if (cy[1] >= 2) {
                    int size = cy[1] == 2 ? 1 : cy[1] == 3 ? 2 : cy[1] == 4 ? 2 : 4;
                    java.lang.reflect.Method setSize = Names.method(net.minecraft.entity.living.mob.monster.SlimeEntity.class, "setSize", int.class);
                    setSize.setAccessible(true);
                    setSize.invoke(m, size);
                    c.lines.add("mspecial i:" + i + " i:" + mob + " i:" + cy[1]);
                }
                if (cy[2] > 0) {
                    m.setOnFireFor(cy[2]);
                    c.lines.add("mfire i:" + i + " i:" + mob + " i:" + cy[2]);
                }
                if (cy[3] >= 0) PinRandom.entity(c, m, 200, cy[3]);
            } else if (k >= CYCLES.length + EQUIP.length) {
                // a bow with Power V (and Looting): the sword's slot is left, the bow drawn from the next tick (as ScenarioBowench.shot)
                if (level() > 0) give(c, 1, 261, 1, 48, 5, 21, level());
                else give(c, 1, 261, 1, 48, 5);
                give(c, 8, 262, 64);
            } else {
                int[] eq = EQUIP[k - CYCLES.length];
                D197.Piece[] pieces = new D197.Piece[5];
                for (int s = 0; s < 5; s++) pieces[s] = D197.piece(s, eq[s], 0);
                MobEntity m = D197.mob(c, 54, x, py, z, 0.0F, pieces);
                mob = m.networkId;
                java.lang.reflect.Field dc = Names.field(MobEntity.class, "inventoryDropChances");
                dc.setAccessible(true);
                float[] chances = (float[]) dc.get(m);
                for (int s = 0; s < 5; s++) {
                    chances[s] = eq[5] / 100.0F;
                    c.lines.add("mdrop i:" + i + " i:" + mob + " i:" + s + " f:" + Integer.toHexString(Float.floatToRawIntBits(eq[5] / 100.0F)));
                }
            }
        }
        // the arrows: the bow selected and drawn, the victim made 4 ticks before the release, aimed and released
        for (int k = CYCLES.length + EQUIP.length; k < start.length - 1; k++) {
            int d = i - start[k];
            if (d == 1) selectSlot(c, 1);
            if (d == 2) ScenarioBowench.useHeld(c);
            if (d == 19) {
                mob = D197.mob(c, ARROW_KINDS[k - CYCLES.length - EQUIP.length], px + 5.5, py, pz + 0.5, 90.0F).networkId;
            }
            if (d == 22) {
                Entity v = entity(c, mob);
                if (v != null && !v.removed) ScenarioBow.aim(c, v);
                ScenarioBow.release(c);
            }
            if (d == ARROW_PERIOD - 1) selectSlot(c, 0);
        }
        // the hits: every 12 ticks from the third of the cycle while the mob lives
        for (int k = 0; k < CYCLES.length + EQUIP.length; k++) {
            int d = i - start[k];
            int len = start[k + 1] - start[k];
            if (d >= 3 && d < len - 8 && (d - 3) % 12 == 0) {
                Entity m = entity(c, mob);
                if (m != null && !m.removed && ((LivingEntity) m).getHealth() > 0.0F) interact(c, mob, 1);
            }
        }
    }
}
