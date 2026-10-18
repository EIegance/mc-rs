package oracle;

/**
 * Variant "b4mp2crowd" (B4): {@link ScenarioB4mp2} with more arrivals: the tenth entity and the following reach the End platform where
 * nine are already standing on each other; their pushes differ from the original's from the arrival of the zombie (OPEN, see
 * docs/decisions/pending/b4-portal-soak.md).
 */
final class ScenarioB4mp2crowd extends ScenarioB4mp2 {
    ScenarioB4mp2crowd() {
        script = new int[][]{{90, 0}, {52, 0}, {50, 0}, {57, 0}, {92, 0}, {120, 0}, {1, 0}, {2, 3}, {42, 0}, {54, 0}, {95, 0}, {43, 1}, {45, 0}, {21, 12}, {20, 0}, {65, 0}};
    }
}
