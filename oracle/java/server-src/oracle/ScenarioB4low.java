package oracle;

/**
 * Variant "b4low" (B4): portals at the bottom of the world. A platform at y 2 in the overworld (stone replaces bedrock), a portal block:
 * the Nether is entered at y 2, from the Nether another at y 1 back to the overworld, and a third from the overworld at y 3.
 */
final class ScenarioB4low extends ScenarioB4legs {
    double[][] legs() {
        return new double[][]{{267.5, 2.0, 200.5}, {40.5, 1.0, 30.5}, {300.5, 3.0, 100.5}};
    }
}
