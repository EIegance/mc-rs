package oracle;

/**
 * Variant "portalplatform" (D156): as "portal" up to the arrival, but at tick 60 the Nether around the portal's column
 * (41 x 41 columns, every height) is filled with netherrack (recorded as {@code nfill}): the PortalForcer finds no air to build
 * the portal in, and makes a platform at the entity. The client stands still after the arrival.
 */
final class ScenarioPortalplatform extends ScenarioPortal {
    ScenarioPortalplatform() {
        spawnPig = false;
        standAfterArrival = true;
    }

    void netherPrep(Ctx c, int nx, int nz) {
        nfill(c, nx - 20, 0, nz - 20, nx + 20, 127, nz + 20, 87);
    }
}
