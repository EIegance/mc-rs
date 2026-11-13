package oracle;

/**
 * Variant "weatherboot": the server was STARTED while it rains ({@link WeatherBoot} wrote a level.dat with {@code raining}), so the
 * Nether and the End, made at start-up with a {@code DerivedWorldData} of the overworld's, were given {@code rain = 1} by
 * {@code World.initWeather} and keep it for the whole run (no sky: {@code tickWeather} does nothing there). The journey is
 * {@link ScenarioEndenter}'s: the player stands in a completed end portal, goes to the End (where {@code sendWorldInfo} tells the client
 * it rains), and stands on the platform; the End's chunks tick with the rain on. Records {@code wboot i:raining i:rainTime i:thundering
 * i:thunderTime i:endRaining} at tick 1 (what the overworld's data says and whether the End's {@code isRaining()} is true), the rest as ScenarioEndenter.
 */
final class ScenarioWeatherboot extends ScenarioEndenter {
    @Override
    boolean secondPlayer() {
        return false;
    }

    @Override
    void script(Ctx c) throws Exception {
        if (c.i == 1) {
            net.minecraft.server.world.ServerWorld end = c.server.worlds[2];
            c.lines.add("wboot i:" + (c.world.getData().isRaining() ? 1 : 0) + " i:" + c.world.getData().getRainTime() + " i:" + (c.world.getData().isThundering() ? 1 : 0)
                    + " i:" + c.world.getData().getThunderTime() + " i:" + (end.isRaining() ? 1 : 0));
        }
        super.script(c);
    }
}
