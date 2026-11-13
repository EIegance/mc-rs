package oracle;

/**
 * Variant "savesoak3" (parity audit, {@code save-off} and the chunk unload queue): the savesoak contraption, but the operator
 * switches saving off at 250 and the area round the contraption is out of the player's view from 300 to 410 and from 640 to 750.
 * {@code ServerChunkCache.tick} unloads nothing while {@code savingDisabled}: the 441 chunks stay loaded and tick (the contraption goes
 * on, its cells keep changing: {@code cdelta}) until {@code save-on} (350, during the first absence: the queue drains 100 a tick;
 * 700, during the second) or until the player comes back (410 / 750 take the queued chunks off the queue). {@code lc i:tick i:size}
 * (every 5 ticks) is {@code ServerChunkCache.size()}.
 */
final class ScenarioSavesoak3 extends ScenarioSavesoak {
    long seed() {
        return 4403L;
    }

    int ticks() {
        return 900;
    }

    void before(Ctx c) throws Exception {
        super.before(c);
        command(c, 250, "save-off");
        command(c, 350, "save-on");
        command(c, 620, "save-off");
        command(c, 700, "save-on");
    }

    void snapshot(Ctx c, boolean record) {
        super.snapshot(c, record);
        if (record && c.i % 5 == 0) c.lines.add("lc i:" + c.i + " i:" + c.world.chunkCache.size());
    }
}
