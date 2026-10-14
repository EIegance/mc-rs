package oracle;

/** Variant "protect2" (D197): {@link ScenarioProtect} with the lava under the burning pig taken away at 93 (the pig lives on and burns). */
final class ScenarioProtect2 extends ScenarioProtect {
    int lavaOff() {
        return 93;
    }
}
