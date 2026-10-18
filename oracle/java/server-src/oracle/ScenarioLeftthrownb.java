package oracle;

/** Variant "leftthrownb" (T2): {@link ScenarioLeftthrown} with the second player killed and respawned (a new player object, the same
 * network id) instead of its connection lost. */
final class ScenarioLeftthrownb extends ScenarioLeftthrown {
    boolean killed() {
        return true;
    }
}
