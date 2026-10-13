package oracle;

/**
 * Variant "portalnarrow" (D156): as "portalplatform", but two corridors 1 wide, 4 long and 4 high are left (a floor, walls of
 * netherrack): there is no room for the 3-deep site of the first search, only for the second search's frame.
 */
final class ScenarioPortalnarrow extends ScenarioPortal {
    ScenarioPortalnarrow() {
        spawnPig = false;
        standAfterArrival = true;
    }

    void netherPrep(Ctx c, int nx, int nz) {
        nfill(c, nx - 20, 0, nz - 20, nx + 20, 127, nz + 20, 87);
        // one along x and one along z (the second search gives up on a column as soon as the first orientation it tries
        // fails, and which one is first comes from the PortalForcer's Random)
        nfill(c, nx, 64, nz, nx + 3, 67, nz, 0);
        nfill(c, nx + 8, 64, nz, nx + 8, 67, nz + 3, 0);
    }
}
