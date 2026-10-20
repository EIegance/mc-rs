package oracle;

import net.minecraft.item.ItemStack;

/**
 * Variant "np7pearl" (NP7): an ender pearl lands after its thrower changed dimension. As "portal" up to the arrival (no pigman):
 * at 92, while the player stands in the overworld portal (the nether portal changes his dimension at about 100), an ender pearl
 * goes into the first slot and is thrown into the air; it lands in the overworld a few ticks after the player arrived in the
 * Nether. {@code EnderPearlEntity.onCollision}: {@code thrower.world == world} is false for a player that has gone through the
 * portal (the same object, {@code setWorld}), so nothing is teleported and no fall damage is taken. The stack is recorded as {@code
 * nheld i:tick i:slot i:id i:count i:damage}.
 */
final class ScenarioNp7pearl extends ScenarioPortal {
    ScenarioNp7pearl() {
        spawnPig = false;
        dumpNetherAt98 = false;
    }

    void before(Ctx c) throws Exception {
        if (c.i == 92) {
            c.p.inventory.items[0] = new ItemStack(368, 3, 0);
            c.lines.add("nheld i:" + c.i + " i:0 i:368 i:3 i:0");
        }
        if (c.i == 93) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(-1, 255, -1, 255, 368, 3, 0, 0.0F, 0.0F, 0.0F));
        super.before(c);
    }
}
