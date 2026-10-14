package oracle;

/**
 * Variant "mobnamed2" (D197): {@link ScenarioMobnamed} with a zombie holding a renamed iron sword ("Cleaver") that walks up
 * and kills the player. {@code EntityDamageSource.getDeathMessage} looks for {@code death.attack.mob.item}, which the language
 * file does not have: the message is the plain {@code death.attack.mob} with the zombie's name.
 */
final class ScenarioMobnamed2 extends ScenarioMobnamed {
    int kind() {
        return 54;
    }

    double dx() {
        return 4.5;
    }

    D197.Piece[] gear() {
        return new D197.Piece[]{D197.piece(0, 267, 0).named("Cleaver")};
    }
}
