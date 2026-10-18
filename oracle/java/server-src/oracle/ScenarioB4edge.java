package oracle;

/**
 * Variant "b4edge" (B4): portals at the edge of the world. A platform at x 29999990.5 in the overworld (blocks exist up to 30000000: a
 * {@code setBlock} beyond is ignored), a portal block: the Nether is entered at x 3749998 (divided by 8); there the server teleports the
 * player to x 4100000.5 and a portal block takes it to the overworld at 32800004, which the destination clamps to 29999872 ({@code
 * MathHelper.clamp((int) x, -29999872, 29999872)}); the third trip starts at the negative edge.
 */
final class ScenarioB4edge extends ScenarioB4legs {
    double[][] legs() {
        return new double[][]{{29999990.5, 70.0, 200.5}, {4100000.5, 64.0, 30.5}, {-29999990.5, 70.0, -200.5}};
    }
}
