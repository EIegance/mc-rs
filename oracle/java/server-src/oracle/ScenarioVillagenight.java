package oracle;

/** Variant "villagenight" (D150): {@link ScenarioVillage} starting at dusk (time of day 12600): the villagers go indoors. */
final class ScenarioVillagenight extends ScenarioVillage {
    long timeOfDay() {
        return 12600L;
    }
}
