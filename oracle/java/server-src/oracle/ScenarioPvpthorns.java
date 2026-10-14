package oracle;

/**
 * Variant "pvpthorns" (D196): {@link ScenarioPvp} with a renamed sword and a victim in thorns armour. At 3 the first player's
 * diamond sword is named "Slayer" ({@code p1name i:tick i:slot u:name}); at 101, when the victim gets its iron helmet and
 * chestplate, the chestplate gets thorns III and the helmet thorns I ({@code p2ench i:tick i:slot i:enchantment i:level}).
 * Each blow that hurts the victim rolls the thorns on the attacker's Random (45%): the attacker takes {@code 1 + nextInt(4)}
 * "thorns" damage with the "damage.thorns" sound (the knockback away from the victim, the invulnerability window, the
 * spawn protection of the attacker's login still counts for 60 ticks), and the chestplate wears by 3 (hurt) or 1. The
 * victim's death message is "death.attack.player.item": the attacker's name and the sword's.
 */
final class ScenarioPvpthorns extends ScenarioPvp {
    void before(Ctx c) throws Exception {
        super.before(c);
        // the attacker's Random before each tick (the thorns rolls draw from it)
        java.lang.reflect.Field rf = Names.field(net.minecraft.entity.Entity.class, "random");
        rf.setAccessible(true);
        java.lang.reflect.Field sf = java.util.Random.class.getDeclaredField("seed");
        sf.setAccessible(true);
        c.lines.add("p1seed i:" + c.i + " l:" + ((java.util.concurrent.atomic.AtomicLong) sf.get(rf.get(c.p))).get());
        if (c.i == 3) {
            String name = "Slayer";
            c.p.inventory.items[1].setName(name);
            StringBuilder u = new StringBuilder("u:");
            for (int k = 0; k < name.length(); k++) u.append(String.format("%04x", (int) name.charAt(k)));
            c.lines.add("p1name i:" + c.i + " i:1 " + u);
        }
        if (c.i == 101) {
            net.minecraft.entity.living.player.PlayerEntity p2 = second(c);
            p2.inventory.armor[2].addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[7], 3);
            p2.inventory.armor[3].addEnchantment(net.minecraft.enchantment.Enchantment.BY_ID[7], 1);
            c.lines.add("p2ench i:" + c.i + " i:2 i:7 i:3");
            c.lines.add("p2ench i:" + c.i + " i:3 i:7 i:1");
        }
    }
}
