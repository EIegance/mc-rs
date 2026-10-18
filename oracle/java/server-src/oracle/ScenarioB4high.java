package oracle;

/**
 * Variant "b4high" (B4): portals near the top of the world. A platform at y 250 in the overworld, a portal block: the Nether is
 * entered at y 250 (above its 128 blocks of terrain), the {@code PortalForcer} builds there; from the Nether another at y 253 back
 * to the overworld (coordinates times eight), and a third from the overworld at y 254.
 */
final class ScenarioB4high extends ScenarioB4legs {
    double[][] legs() {
        return new double[][]{{267.5, 250.0, 200.5}, {40.5, 253.0, 30.5}, {300.5, 254.0, 100.5}};
    }
}
