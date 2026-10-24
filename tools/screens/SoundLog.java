package screens;

import java.io.File;

import net.minecraft.client.Minecraft;
import net.minecraft.client.network.handler.ClientNetworkHandler;
import net.minecraft.client.options.GameOptions;
import net.minecraft.client.sound.SoundEngine;
import net.minecraft.entity.Entity;
import net.minecraft.client.resource.manager.ResourceManager;
import oracle.Names;

/**
 * SNDAUDIT (check_sound_audit.py): the original client's sound engine, replaced by one that only logs. Every call that reaches the engine (the three
 * {@code play} forms, {@code playRecord}, {@code playLater}, the delayed events when they fall due) prints one line to stdout before any filter
 * (volume, pitch, the sound existing, the slider), so the log is what the game ASKED to play:
 *
 * {@code SND jt=<client ticks in the world so far> k=<P positional|G gui|E entity|R record|L later|D delayed> n=<0|1 from a packet handler> name x y z vol pitch [extra]}
 *
 * The packet handlers are told by the stack ({@code ClientNetworkHandler}): their sounds arrive when the integrated server's thread gets to them,
 * the others are the client's own and tick exact.
 */
final class SoundLog extends SoundEngine {
    private final SceneShot shot;
    private final java.util.List<DelayedEvent> later = new java.util.ArrayList<DelayedEvent>();

    SoundLog(SceneShot shot, ResourceManager rm, GameOptions options, File assets) {
        super(rm, options, assets);
        this.shot = shot;
    }

    static void install(SceneShot mc) throws Exception {
        ResourceManager rm = (ResourceManager) Names.field(Minecraft.class, "resourceManager").get(mc);
        File assets = (File) Names.field(Minecraft.class, "assetsDir").get(mc);
        mc.soundEngine = new SoundLog(mc, rm, mc.options, assets);
    }

    private static int net() {
        String want = ClientNetworkHandler.class.getName();
        for (StackTraceElement e : new Throwable().getStackTrace()) {
            if (e.getClassName().equals(want)) {
                return 1;
            }
        }
        return 0;
    }

    private void line(String kind, String id, double x, double y, double z, float volume, float pitch, String extra) {
        System.out.println("SND jt=" + shot.soundTicks() + " k=" + kind + " n=" + net() + " name=" + id + " x=" + (float) x + " y=" + (float) y + " z=" + (float) z
            + " vol=" + volume + " pitch=" + pitch + extra);
    }

    @Override
    public void play(String id, float x, float y, float z, float volume, float pitch) {
        line("P", id, x, y, z, volume, pitch, "");
    }

    @Override
    public void play(String id, float volume, float pitch) {
        line("G", id, 0, 0, 0, volume, pitch, "");
    }

    @Override
    public void play(String id, Entity source, float volume, float pitch, boolean priority) {
        line("E", String.valueOf(id), source == null ? 0 : source.x, source == null ? 0 : source.y, source == null ? 0 : source.z, volume, pitch,
            " id=" + (source == null ? -1 : source.networkId) + " prio=" + priority);
    }

    @Override
    public void playRecord(String id, float x, float y, float z) {
        line("R", String.valueOf(id), x, y, z, 0.0F, 1.0F, "");
    }

    @Override
    public void playLater(String id, float x, float y, float z, float volume, float pitch, int delay) {
        line("L", id, x, y, z, volume, pitch, " delay=" + delay);
        later.add(new DelayedEvent(id, x, y, z, volume, pitch, delay));
    }

    @Override
    public void tickDelayedEvents() {
        java.util.Iterator<DelayedEvent> it = later.iterator();
        while (it.hasNext()) {
            DelayedEvent d = it.next();
            d.delay--;
            if (d.delay <= 0) {
                line("D", d.id, d.x, d.y, d.z, d.volume, d.pitch, "");
                it.remove();
            }
        }
    }

    @Override
    public void update(net.minecraft.entity.living.LivingEntity listener, float tickDelta) {
    }

    @Override
    public void tickMusic() {
    }

    @Override
    public void stop() {
    }

    @Override
    public void pause() {
    }

    @Override
    public void resume() {
    }
}
