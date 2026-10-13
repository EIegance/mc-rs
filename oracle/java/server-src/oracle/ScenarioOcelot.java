package oracle;

import net.minecraft.entity.Entity;
import net.minecraft.entity.living.mob.passive.animal.tameable.OcelotEntity;
import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "ocelot" (D172): ocelots. Day, normal difficulty, a stone platform (cleared above) round the player, who holds
 * raw fish (slot 0), has Resistance V and an iron sword (slot 1). On the platform a chest, a lit furnace and the two halves
 * of a bed (cats sit on them), and a wall with a creeper and an untamed ocelot behind it.
 * <pre>
 *   3    ocelot A (untamed) 6 blocks out: tempted by the fish it comes close (it sneaks, runs: the stance follows the
 *        movement speed); the player right-clicks it every 25 ticks from 40 until it is tamed (a third of the time:
 *        a random skin, the owner, sitting); then the player selects the empty slot 2 and clicks it (the owner's
 *        click toggles sitting)
 *   3    ocelots C and D tamed by the probe ({@code otame i:tick i:networkId i:skin}); at 120 the player feeds both fish
 *        (love: purring, after 60 ticks together a kitten); they follow him and, now and then, sit on the chest, the
 *        furnace or the bed
 *   3    ocelot E (untamed) 11 blocks away with a chicken behind it: its Random pinned ({@code epin}) so that the
 *        chicken target roll succeeds; it hunts the chicken
 *   3    a creeper and an untamed ocelot G behind the wall: the creeper flees the ocelot
 * </pre>
 * 900 ticks.
 */
final class ScenarioOcelot extends Scenario {
    int px, py, pz;
    int a = -1, c1 = -1, d1 = -1, e1 = -1, h1 = -1, i1 = -1;

    static OcelotEntity oc(Entity e) {
        return (OcelotEntity) e;
    }

    void before(Ctx c) throws Exception {
        standStill(c);
        // the end: every mob saved, read back and saved again (the round trip the port's NBT is checked against)
        if (c.i == 900) D157.dumpNbt(c, 879, net.minecraft.entity.living.mob.passive.animal.tameable.OcelotEntity.class);
        if (c.i == 1) {
            c.world.difficulty = 2;
            c.lines.add("hdiff i:1 i:2");
        }
        if (c.i == 2) {
            px = MathHelper.floor(c.p.x);
            py = MathHelper.floor(c.p.y);
            pz = MathHelper.floor(c.p.z);
            D172.fill(c, px - 16, py, pz - 14, px + 16, py + 4, pz + 14, 0, 0);
            D172.fill(c, px - 16, py - 1, pz - 14, px + 16, py - 1, pz + 14, 1, 0);
            // the cats' seats: a chest, a lit furnace, a bed (foot at z, head at z + 1)
            D172.fill(c, px + 4, py, pz + 2, px + 4, py, pz + 2, 54, 2);
            D172.fill(c, px + 6, py, pz + 2, px + 6, py, pz + 2, 62, 2);
            D172.fill(c, px - 4, py, pz + 3, px - 4, py, pz + 3, 26, 0);
            D172.fill(c, px - 4, py, pz + 4, px - 4, py, pz + 4, 26, 8);
            // the wall west of the player, the creeper and ocelot G behind it
            D172.fill(c, px - 9, py, pz - 14, px - 9, py + 3, pz + 14, 1, 0);
            c.p.addStatusEffect(new net.minecraft.entity.living.effect.StatusEffectInstance(11, 100000, 4));
            c.lines.add("effect i:2 i:11 i:100000 i:4");
            c.p.inventory.items[0] = new ItemStack(349, 40, 0);
            c.lines.add("give i:2 i:0 i:349 i:40 i:0");
            c.p.inventory.items[1] = new ItemStack(267, 1, 0);
            c.lines.add("give i:2 i:1 i:267 i:1 i:0");
        }
        if (c.i == 3) {
            a = D172.make(c, 98, px - 6.5, py, pz + 5.5, 0.0F, 2, true).networkId;
            c1 = D172.make(c, 98, px + 2.5, py, pz + 1.5, 90.0F, 2, true).networkId;
            d1 = D172.make(c, 98, px + 4.5, py, pz - 2.5, 180.0F, 2, true).networkId;
            tame(c, c1, 1);
            tame(c, d1, 2);
            h1 = D172.make(c, 98, px + 1.5, py, pz + 5.5, 270.0F, 2, true).networkId;
            i1 = D172.make(c, 98, px - 2.5, py, pz - 3.5, 45.0F, 2, true).networkId;
            tame(c, h1, 3);
            tame(c, i1, 1);
            e1 = D172.make(c, 98, px + 9.5, py, pz - 7.5, 0.0F, 2, true).networkId;
            D172.make(c, 93, px + 9.5, py, pz - 10.5, 0.0F, 2, true);
            PinRandom.entity(c, entity(c, e1), 750, 0);
            D172.make(c, 50, px - 13.5, py, pz - 4.5, 0.0F, 2, true);
            D172.make(c, 98, px - 12.5, py, pz - 1.5, 0.0F, 2, true);
        }
        if (a >= 0 && tamedAtTick < 0 && entity(c, a) != null && oc(entity(c, a)).isTamed()) tamedAtTick = c.i;
        // fish for the untamed ocelot until it is tamed; then the empty hand: the owner's click toggles its sitting
        if (c.i >= 40 && c.i % 25 == 15 && tamedAtTick < 0) interact(c, a, 0);
        if (tamedAtTick >= 0 && c.i == tamedAtTick + 30) selectSlot(c, 2);
        if (tamedAtTick >= 0 && c.i == tamedAtTick + 33) interact(c, a, 0);
        if (tamedAtTick >= 0 && c.i == tamedAtTick + 36) selectSlot(c, 0);
        // love for the two tame ocelots (fish in hand)
        if (c.i == 200 && entity(c, c1) != null) interact(c, c1, 0);
        if (c.i == 203 && entity(c, d1) != null) interact(c, d1, 0);
        // the fish away: the cats no longer follow it and may go and sit on the chest, the furnace and the bed
        if (c.i == 230) selectSlot(c, 3);
    }

    int tamedAtTick = -1;

    void tame(Ctx c, int nid, int skin) throws Exception {
        OcelotEntity o = oc(entity(c, nid));
        o.setTamed(true);
        o.setOwnerName(c.p.getCommandSourceName());
        o.setCatVariant(skin);
        c.lines.add("otame i:" + c.i + " i:" + nid + " i:" + skin);
    }
}
