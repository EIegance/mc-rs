package net.minecraft.world.chunk.storage.io;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * The probe's own "File IO Thread" (the original's ChunkIo, clean-room: a task list, a thread of priority 1 that
 * runs one task at a time with 10 ms between them, 25 ms when idle, and the registered / completed counters that
 * waitUntilFinished compares), with a gate the probe controls through system properties. The probe jar precedes
 * server.jar on the class path and tiny-remapper gives this class the official name, so the original's
 * AnvilChunkStorage and AnvilWorldStorage use this one; without the properties it behaves as the original.
 *
 * <p>Why: the capture was non-deterministic across the server's autosave (every 900 ticks), at chunk unloads and
 * after a dimension change. A chunk save puts the chunk's ChunkPos into the storage's HashSet&lt;ChunkPos&gt;
 * queuedChunks on the server thread, and this thread removes it after writing the chunk. ChunkPos.hashCode is x ^ z,
 * so the set's bins hold many equal hashes and are treeified, and inserting into a treeified bin makes
 * HashMap.tieBreakOrder generate the new key's identity hash on the inserting thread - whether a bin is treeified at
 * that moment depends on how many entries this thread has already removed. HotSpot's identity hashes are a per-thread
 * xorshift sequence: one draw more or less on the server thread shifts every identity hash it generates afterwards,
 * so the tickorder records (the ticking chunks' identity hashes, which order World.tickingChunks' tree bins) differ,
 * then the random block ticks and World.random. Measured: tick 900 of a 1000-tick capture drew 865, 866 or 867
 * identity hashes depending on the run, and every run with 866 or 865 diverged there.
 *
 * <p>The gate (PlayerProbe.drainIo): while the probe runs a tick the property {@code oracle.iogate} is
 * {@code closed:<n>} and this thread leaves its queue alone (it answers {@code oracle.iogate.state = parked:<n>} and
 * polls); between ticks, when a task was registered ({@code oracle.iogate.pending = 1}, set here on the server
 * thread), the probe sets {@code open:<n>}, this thread writes everything and answers {@code idle:<n>} once
 * registered == completed, and the probe closes the gate again and waits for {@code parked:<n>} before the next tick.
 * The server thread's identity hashes thus do not depend on the clock, the class is loaded by the game exactly where
 * the original was (the load itself draws two identity hashes on the loading thread), and a chunk loaded again is
 * always read from the file. What the game computes is unchanged: the queue's contents are what the file gets.
 */
public class ChunkIo implements Runnable {
    public static final ChunkIo INSTANCE = new ChunkIo();
    private List<ChunkIoTask> tasks = Collections.<ChunkIoTask>synchronizedList(new ArrayList<ChunkIoTask>());
    private volatile long registered;
    private volatile long completed;
    private volatile boolean waiting;

    private ChunkIo() {
        Thread thread = new Thread(this, "File IO Thread");
        thread.setPriority(1);
        thread.start();
    }

    @Override
    public void run() {
        while (true) {
            this.runTasks();
        }
    }

    private static void pause(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException e) {
            e.printStackTrace();
        }
    }

    private void runTasks() {
        String gate = System.getProperty("oracle.iogate");
        if (gate != null) {
            if (gate.startsWith("closed:")) {
                System.setProperty("oracle.iogate.state", "parked:" + gate.substring(7));
                do {
                    pause(1L);
                    gate = System.getProperty("oracle.iogate");
                } while (gate.startsWith("closed:"));
            }
            if (gate.startsWith("open:") && this.registered == this.completed) {
                System.setProperty("oracle.iogate.state", "idle:" + gate.substring(5));
            }
        }
        for (int i = 0; i < this.tasks.size(); i++) {
            ChunkIoTask task = this.tasks.get(i);
            if (!task.run()) {
                this.tasks.remove(i--);
                this.completed++;
            }
            pause(this.waiting || gate != null ? 0L : 10L);
        }
        if (this.tasks.isEmpty()) {
            pause(gate != null ? 1L : 25L);
        }
    }

    public void registerTask(ChunkIoTask task) {
        if (!this.tasks.contains(task)) {
            this.registered++;
            this.tasks.add(task);
            if (System.getProperty("oracle.iogate") != null) {
                System.setProperty("oracle.iogate.pending", "1");
            }
        }
    }

    public void waitUntilFinished() throws InterruptedException {
        // a caller that waits for the queue while the probe's gate is shut (the integrated probe's shutdown between two sessions) opens it:
        // everything was registered before this call, on the server thread, with this thread parked
        String gate = System.getProperty("oracle.iogate");
        if (gate != null && gate.startsWith("closed:")) {
            System.setProperty("oracle.iogate", "open:w" + gate.substring(7));
        }
        this.waiting = true;
        while (this.registered != this.completed) {
            Thread.sleep(10L);
        }
        this.waiting = false;
    }
}
