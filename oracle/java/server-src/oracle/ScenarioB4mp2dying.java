package oracle;

/**
 * Variant "b4mp2dying" (B4): {@link ScenarioB4mp2} with mobs that are dying (health 0, {@code extra} 1) among the entities that go from the
 * Nether to the End: {@code PlayerManager.changeDimension} neither adds nor places what is not {@code isAlive()}, the copy made from its
 * NBT is all that arrives.
 */
final class ScenarioB4mp2dying extends ScenarioB4mp2 {
    ScenarioB4mp2dying() {
        script = new int[][]{{90, 1}, {57, 1}, {90, 0}, {52, 1}, {120, 1}};
    }
}
