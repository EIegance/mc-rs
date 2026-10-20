package oracle;

/** Variant "np10thorns2" (NP10): as {@link ScenarioNp10thorns}, but the shooter dies and respawns instead of leaving. */
final class ScenarioNp10thorns2 extends ScenarioNp10thorns {
    boolean quit() {
        return false;
    }
}
