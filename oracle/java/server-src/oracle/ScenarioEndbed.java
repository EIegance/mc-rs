package oracle;

import net.minecraft.util.math.MathHelper;

/**
 * Variant "endbed" (D197): a bed used in the End explodes like one in the Nether ({@code BedBlock.use}: the dimension has no spawn
 * point, so both halves are removed and {@code world.explode(null, foot, 5.0F, true, true)} makes the blast, with fire).
 * The blast's fire (a roll on the explosion's own unseeded Random) needs an air cell that renders solid under it, and the
 * End's main island has end stone within reach of the arrival platform at (100, 48, 0). So after the portal journey of
 * {@link ScenarioEndenter} a strip of glass (3 wide) is laid east from the platform at the arrival, ending in a slab of glass
 * (four layers) over the void at x 120 to 128; the client walks along it (a block per tick, 22 ticks), two beds in a row (set
 * with flags 2) appear two blocks beside it at 26, and at 29 it right-clicks the head of the first with a diamond sword (given
 * at 3). The blast is centred on the block beyond the head, the second bed's foot; glass is destroyed, nothing can burn.
 */
final class ScenarioEndbed extends ScenarioEndenter {
    int hx, hy, hz;

    void endTick(Ctx c, int since) throws Exception {
        if (since == 1) {
            int bx = MathHelper.floor(c.p.x), by = MathHelper.floor(c.p.y) - 1, bz = MathHelper.floor(c.p.z);
            for (int dx = 3; dx <= 24; dx++) for (int dz = -1; dz <= 1; dz++) xsetb(c, bx + dx, by, bz + dz, 20, 0, 2);
            for (int dy = -3; dy <= 0; dy++) for (int dx = 20; dx <= 28; dx++) for (int dz = -4; dz <= 4; dz++) xsetb(c, bx + dx, by + dy, bz + dz, 20, 0, 2);
        }
        if (since == 3) held(c, 0, 276, 1, 0);
        if (since == 26) {
            int x = MathHelper.floor(c.p.x) - 1;
            int y = MathHelper.floor(c.p.y);
            int z = MathHelper.floor(c.p.z) + 2;
            // two beds facing east (metadata 3: the head is the foot's eastern neighbour)
            xsetb(c, x, y, z, 26, 3, 2);
            xsetb(c, x + 1, y, z, 26, 11, 2);
            xsetb(c, x + 2, y, z, 26, 3, 2);
            xsetb(c, x + 3, y, z, 26, 11, 2);
            hx = x + 1;
            hy = y;
            hz = z;
        }
        if (since == 29) click(c, hx, hy, hz, 1, c.p.inventory.items[c.p.inventory.selectedSlot]);
    }

    void endStep(Ctx c, int since) throws Exception {
        if (since >= 2 && since < 24) step(c, 1.0, 0.0, true);
        else step(c, 0, 0, true);
    }
}
