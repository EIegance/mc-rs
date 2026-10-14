package oracle;

import net.minecraft.item.ItemStack;
import net.minecraft.util.math.MathHelper;

/**
 * Variant "netherbed" (D196): a bed used in the Nether explodes ({@code BedBlock.use}: the dimension has no spawn point; both
 * halves are removed and {@code world.explode(null, foot, 5.0F, true, true)} makes the blast, with fire). After the portal
 * journey of {@link ScenarioNether} the Nether around the arrival is a room (73 x 73 x 61 blocks) of air in a shell of glass
 * (the floor 14 layers thick, the walls four) over netherrack: the blast can start no fire (the fire needs a block that renders
 * solid under an air block it reaches; the roll uses an unseeded Random), and it digs into glass only. The client walks ten
 * blocks away from the portal; at 100 ticks after the arrival a bed (foot and head, set with flags 2) appears six blocks
 * ahead of it, and at 102 the client right-clicks the head with the held diamond sword.
 */
final class ScenarioNetherbed extends ScenarioNether {
    ScenarioNetherbed() {
        walkTicks = 40;
    }

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 36;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 25, nz + r + 4, 87);
        nfill(c, nx - r - 4, 26, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

    int hx, hy, hz;

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 100) {
            int x = MathHelper.floor(c.p.x + offX(6.0, 0.0));
            int y = MathHelper.floor(c.p.y);
            int z = MathHelper.floor(c.p.z + offZ(6.0, 0.0));
            nsetb(c, x, y, z, 26, 0, 2);
            nsetb(c, x, y, z + 1, 26, 8, 2);
            hx = x;
            hy = y;
            hz = z + 1;
        }
        if (since == 102) {
            ItemStack held = c.p.inventory.items[c.p.inventory.selectedSlot];
            PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(hx, hy, hz, 1, held == null ? -1 : held.id, held == null ? 0 : held.size, held == null ? 0 : held.getMetadata(), 0.5F, 0.5F, 0.5F));
        }
    }
}
