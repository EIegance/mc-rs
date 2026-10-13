package oracle;

/**
 * Variant "netherghast" (D158): ghasts in the Nether. After the portal journey of {@link ScenarioNether} the Nether around the
 * arrival is a room (49 x 49 x 61 blocks) of air in a shell of glass four layers thick over netherrack: the fireballs' explosions
 * can start no fire (the fire needs a block that renders solid under an air block they reach; the roll uses an unseeded
 * Random), and the floor, walls and ceiling are glass. 60 ticks after the arrival two ghasts appear in the air, one 9 blocks
 * from the player (initialized), one further away; a third 200 ticks after. The client turns to the ghast it fights, hits
 * every fireball that comes within 5 blocks of him but the first two (those hit him: their damage and their explosions), which
 * sends it back along his look vector at the ghast: it kills it (a fireball the player deflects kills a ghast whatever its
 * health).
 */
final class ScenarioNetherghast extends ScenarioNether {
    int[] ghasts = {-1, -1, -1};
    java.util.Set<Integer> seen = new java.util.HashSet<Integer>();
    java.util.Set<Integer> hit = new java.util.HashSet<Integer>();

    void netherPrep(Ctx c, int nx, int nz) {
        int r = 24;
        nfill(c, nx - r - 4, 0, nz - r - 4, nx + r + 4, 35, nz + r + 4, 87);
        nfill(c, nx - r - 4, 36, nz - r - 4, nx + r + 4, 104, nz + r + 4, 20);
        nfill(c, nx - r, 40, nz - r, nx + r, 100, nz + r, 0);
    }

    void netherTick(Ctx c, int since) throws Exception {
        if (since == 20) selectSlot(c, 1);
        if (since == 60) {
            ghasts[0] = nspawn(c, 56, c.p.x + offX(9.0, 0.0), c.p.y + 0.5, c.p.z + offZ(9.0, 0.0), 0.0F, true, -1);
            ghasts[1] = nspawn(c, 56, c.p.x + offX(16.0, -8.0), c.p.y + 1.0, c.p.z + offZ(16.0, -8.0), 90.0F, false, -1);
        }
        if (since == 200) ghasts[2] = nspawn(c, 56, c.p.x + offX(8.0, 6.0), c.p.y + 4.0, c.p.z + offZ(8.0, 6.0), 180.0F, false, -1);
        // face the first ghast that is still alive
        for (int id : ghasts) {
            if (id < 0) continue;
            net.minecraft.entity.Entity g = nentity(c, id);
            if (g == null || g.removed || ((net.minecraft.entity.living.LivingEntity) g).getHealth() <= 0.0F) continue;
            lookAt(c, g);
            break;
        }
        // the fireballs: the first one is let through, then every one within 5 blocks is hit once
        for (Object o : c.server.worlds[1].entities) {
            if (!(o instanceof net.minecraft.entity.projectile.ProjectileEntity)) continue;
            net.minecraft.entity.Entity f = (net.minecraft.entity.Entity) o;
            if (f.removed) continue;
            seen.add(f.networkId);
            if (seen.size() <= 2 || hit.contains(f.networkId)) continue;
            double dx = f.x - c.p.x, dy = f.y - c.p.y, dz = f.z - c.p.z;
            if (dx * dx + dy * dy + dz * dz < 25.0) {
                hit.add(f.networkId);
                interact(c, f.networkId, 1);
                break;
            }
        }
    }
}
