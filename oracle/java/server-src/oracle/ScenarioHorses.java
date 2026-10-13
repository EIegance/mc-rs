package oracle;

import net.minecraft.entity.EntityData;
import net.minecraft.entity.living.LivingEntity;
import net.minecraft.entity.living.mob.MobEntity;
import net.minecraft.item.ItemStack;

/**
 * Variant "horses": four wild horses level with the player, each initialized as the population does (the group's
 * data shared: type, variant, attributes from the horse's own Random; one in five is a foal), then fed wheat, sugar,
 * an apple, bread, a hay bale and a golden apple (temper, healing, growing up, the eating sound), poked with a stick
 * (the angry sound, rearing), and one is hit with an iron sword until it dies. Records
 * {@code horsehash i:networkId i:hash}: the identity hash of the jump strength attribute instance (the tracker's set
 * order). A second player joins at 40.
 */
final class ScenarioHorses extends Scenario {
    int[] ids;

    void before(Ctx c) throws Exception {
        standStill(c);
        if (c.i == 2) {
            ids = placeMobs(c, 100, 100, 100, 100);
            EntityData data = null;
            for (int id : ids) {
                MobEntity e = (MobEntity) entity(c, id);
                data = e.initialize(data);
                java.lang.reflect.Field f = Names.field(net.minecraft.entity.living.mob.passive.animal.HorseBaseEntity.class, "JUMP_STRENGTH_ATTRIBUTE");
                f.setAccessible(true);
                Object attr = f.get(null);
                c.lines.add("horsehash i:" + id + " i:" + System.identityHashCode(((LivingEntity) e).getAttribute((net.minecraft.entity.living.attribute.EntityAttribute) attr)));
            }
            c.p.inventory.items[0] = new ItemStack(296, 8, 0);
            c.p.inventory.items[1] = new ItemStack(353, 8, 0);
            c.p.inventory.items[2] = new ItemStack(260, 8, 0);
            c.p.inventory.items[3] = new ItemStack(297, 4, 0);
            c.p.inventory.items[4] = new ItemStack(170, 4, 0);
            c.p.inventory.items[5] = new ItemStack(322, 2, 0);
            c.p.inventory.items[6] = new ItemStack(280, 4, 0);
            c.p.inventory.items[7] = new ItemStack(267, 1, 0);
        }
        if (c.i == 10 || c.i == 14) interact(c, ids[0], 0);
        if (c.i == 18) selectSlot(c, 1);
        if (c.i == 20) interact(c, ids[1], 0);
        if (c.i == 24) selectSlot(c, 2);
        if (c.i == 26) interact(c, ids[2], 0);
        if (c.i == 30) selectSlot(c, 3);
        if (c.i == 32) interact(c, ids[3], 0);
        if (c.i == 36) selectSlot(c, 4);
        if (c.i == 38) interact(c, ids[0], 0);
        if (c.i == 42) selectSlot(c, 5);
        if (c.i == 44) interact(c, ids[1], 0);
        if (c.i == 48) selectSlot(c, 6);
        if (c.i == 50) interact(c, ids[2], 0);
        if (c.i == 52) interact(c, ids[3], 0);
        if (c.i == 60) selectSlot(c, 7);
        if (c.i >= 70 && c.i < 230 && (c.i - 70) % 14 == 0) interact(c, ids[3], 1);
    }
}
