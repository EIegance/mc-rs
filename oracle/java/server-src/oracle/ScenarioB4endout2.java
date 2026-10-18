package oracle;

/**
 * Variant "b4endout2" (B4): {@link ScenarioB4endout} with the end portal block on the chunk border (z = 0: the spider's box reaches the
 * chunk z = -1, which the overworld has not loaded at x = 6): the old object's move goes on in the overworld after the portal block
 * (its world is the overworld from {@code changeDimension} on) and the cells it reads there load, i.e. generate, that chunk (OPEN, see
 * docs/decisions/pending/b4-portal-soak.md).
 */
final class ScenarioB4endout2 extends ScenarioB4endout {
    ScenarioB4endout2() {
        zoff = 0;
        script = new int[][]{{90, 0}, {52, 0}};
    }
}
