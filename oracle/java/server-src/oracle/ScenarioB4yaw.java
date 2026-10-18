package oracle;

/**
 * Variant "b4yaw" (B4): the portal trips of {@link ScenarioB4legs} with the player looking somewhere (yaw 123.5, pitch 17): what the
 * crossing does to the facing, into the Nether and back.
 */
final class ScenarioB4yaw extends ScenarioB4legs {
    double[][] legs() {
        return new double[][]{{267.5, 70.0, 200.5}, {40.5, 64.0, 30.5}, {-90.5, 70.0, 77.5}};
    }

    void ptp(Ctx c, double x, double y, double z) {
        me(c).networkHandler.teleport(x, y, z, 123.5F, 17.0F);
        c.lines.add("ptp i:" + c.i + " d:" + d(x) + " d:" + d(y) + " d:" + d(z) + " f:" + f(123.5F) + " f:" + f(17.0F));
    }
}
