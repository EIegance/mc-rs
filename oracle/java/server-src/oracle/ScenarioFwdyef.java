package oracle;

/**
 * Variant "fwdyef": {@link ScenarioFwdye} with the second player's offence at 52 a faded star: a star with an Explosion tag in slot 1
 * and a dye of damage 40 in slot 2 ({@code FireworksRecipe.matches}' third branch reads {@code DyeItem.COLORS[40]}).
 */
final class ScenarioFwdyef extends ScenarioFwdye {
    @Override
    void offence(Ctx c) throws Exception {
        set2(c, 48, 1, star());
        set2(c, 52, 2, dye(40));
    }
}
