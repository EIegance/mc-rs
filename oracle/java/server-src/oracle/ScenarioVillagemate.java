package oracle;

/**
 * Variant "villagemate" (D150): {@link ScenarioVillage} with eight villagers close to each other in the middle of two rows of seven huts: the villagers find twenty
 * doors (a population below a third of them may mate), so they mate when a goal check passes (one in 500), the baby plays,
 * grows. 880 ticks (the server saves at 900).
 */
final class ScenarioVillagemate extends ScenarioVillage {
    int huts() {
        return 7;
    }

    int spacing() {
        return 6;
    }

    int rows() {
        return 2;
    }

    int zmin() {
        return -18;
    }

    double[][] spots() {
        return new double[][]{{px + 24.5, pz + 5.5}, {px + 26.5, pz + 7.5}, {px + 22.5, pz + 6.5}, {px + 24.5, pz + 3.5}, {px + 27.5, pz + 4.5}, {px + 21.5, pz + 4.5}, {px + 28.5, pz + 6.5}, {px + 25.5, pz + 7.5}};
    }
}
