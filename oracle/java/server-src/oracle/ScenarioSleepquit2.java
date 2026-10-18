package oracle;

/** Variant "sleepquit2" (S1): {@link ScenarioSleepquit} with the bed removed before the sleeper comes back. */
final class ScenarioSleepquit2 extends ScenarioSleepquit {
    boolean bedPresent() {
        return false;
    }
}
