package screens;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStreamReader;
import java.net.Proxy;
import java.util.Properties;

import net.minecraft.client.Minecraft;
import net.minecraft.client.Session;
import net.minecraft.util.math.MathHelper;

/**
 * P7-2: the ORIGINAL 1.6.4 client on a DEDICATED server (a socket, not the integrated server): joins {@code connect=host:port} and, once the
 * file {@code go=<path>} exists (the driver has put the player in place with console commands), plays the scripted input of the
 * check_p8_6_inside.py scenes ({@code simkeys}, {@code simlook}, {@code simuse}: from live tick N on) and logs one {@code SIM} line per live
 * tick (the body, the held stack, the blocks of its column), then ends. Nothing is pinned; the window never takes the mouse.
 */
public final class NetShot extends Minecraft {
    private final Properties scene;
    private final File go;
    private int ticksInWorld;
    private int live = -1;
    private final int total;
    private final java.util.TreeMap<Integer, String> keys = new java.util.TreeMap<Integer, String>();
    private final java.util.TreeMap<Integer, float[]> looks = new java.util.TreeMap<Integer, float[]>();
    private final java.util.TreeMap<Integer, Boolean> uses = new java.util.TreeMap<Integer, Boolean>();
    private boolean announced;

    private NetShot(Session s, File gameDir, File assets, Properties scene) {
        super(s, 854, 480, false, false, gameDir, assets, new File(gameDir, "resourcepacks"), Proxy.NO_PROXY, "1.6.4");
        this.scene = scene;
        this.go = new File(scene.getProperty("go"));
        this.total = Integer.parseInt(scene.getProperty("simfreeze", "60").trim());
        for (String e : scene.getProperty("simkeys", "").split(";")) {
            if (!e.trim().isEmpty()) {
                String[] kv = e.trim().split(":", -1);
                keys.put(Integer.parseInt(kv[0].trim()), kv.length > 1 ? kv[1].trim() : "");
            }
        }
        for (String e : scene.getProperty("simlook", "").split(";")) {
            if (!e.trim().isEmpty()) {
                String[] kv = e.trim().split(":", -1);
                String[] a = kv[1].split(",");
                looks.put(Integer.parseInt(kv[0].trim()), new float[] {Float.parseFloat(a[0].trim()), Float.parseFloat(a[1].trim())});
            }
        }
        for (String e : scene.getProperty("simuse", "").split(";")) {
            if (!e.trim().isEmpty()) {
                String[] kv = e.trim().split(":", -1);
                uses.put(Integer.parseInt(kv[0].trim()), kv[1].trim().equals("1"));
            }
        }
    }

    public static void main(String[] args) throws Exception {
        Properties p = new Properties();
        InputStreamReader r = new InputStreamReader(new FileInputStream(new File(args[0])), "UTF-8");
        p.load(r);
        r.close();
        System.setProperty("java.net.preferIPv4Stack", "true");
        NetShot mc = new NetShot(new Session(p.getProperty("username", "Oracle"), "-"), new File(args[1]), new File(args[2]), p);
        String[] hp = p.getProperty("connect").split(":");
        mc.setStartupServer(hp[0], Integer.parseInt(hp[1]));
        Thread.currentThread().setName("Minecraft main thread");
        mc.run();
    }

    @Override
    public void lockMouse() {
        // never grab the user's mouse
    }

    @Override
    public void tick() {
        super.tick();
        if (this.world == null || this.player == null) {
            return;
        }
        ticksInWorld++;
        if (!announced && ticksInWorld > 5) {
            announced = true;
            System.out.println("NETSHOT in world");
        }
        if (live < 0) {
            if (go.exists()) {
                live = 0;
            } else {
                return;
            }
        }
        net.minecraft.entity.living.player.PlayerEntity pl = this.player;
        live++;
        // (the line of live tick s is the state after that tick, as SceneShot's SIM lines)
        System.out.println("SIM s=" + live + " ms=" + (System.nanoTime() / 1000000L) + " x=" + pl.x + " y=" + pl.y + " z=" + pl.z + " ground=" + pl.onGround
            + " vy=" + pl.velocityY + " minY=" + pl.shape.minY + " yaw=" + pl.yaw + " pitch=" + pl.pitch + " vx=" + pl.velocityX + " vz=" + pl.velocityZ + column(pl));
        if (live >= total) {
            System.out.println("NETSHOT done");
            System.out.flush();
            System.exit(0);
        }
        // the keys the next tick (live + 1) reads
        java.util.Map.Entry<Integer, String> e = keys.floorEntry(live + 1);
        String k = e == null ? "" : e.getValue();
        this.options.forwardKey.pressed = k.indexOf('f') >= 0;
        this.options.backKey.pressed = k.indexOf('b') >= 0;
        this.options.leftKey.pressed = k.indexOf('l') >= 0;
        this.options.rightKey.pressed = k.indexOf('r') >= 0;
        this.options.jumpKey.pressed = k.indexOf('j') >= 0;
        this.options.sneakKey.pressed = k.indexOf('s') >= 0;
        java.util.Map.Entry<Integer, float[]> le = looks.floorEntry(live + 1);
        if (le != null) {
            pl.yaw = le.getValue()[0];
            pl.pitch = le.getValue()[1];
        }
        java.util.Map.Entry<Integer, Boolean> ue = uses.floorEntry(live + 1);
        this.options.useKey.pressed = ue != null && ue.getValue();
    }

    private String column(net.minecraft.entity.living.player.PlayerEntity pl) {
        StringBuilder b = new StringBuilder(" col=");
        int bx = MathHelper.floor(pl.x), bz = MathHelper.floor(pl.z);
        for (int y = 3; y <= 30; y++) {
            int id = this.world.getBlock(bx, y, bz);
            if (id != 0) {
                b.append(y).append(':').append(id).append('/').append(this.world.getBlockMetadata(bx, y, bz)).append(',');
            }
        }
        // the cells east and west of the column at feet height (where the edge cases place)
        b.append(" side=");
        for (int dx = -1; dx <= 1; dx += 2) {
            b.append(this.world.getBlock(bx + dx, MathHelper.floor(pl.shape.minY + 0.001), bz)).append('/');
        }
        net.minecraft.item.ItemStack held = pl.inventory.getSelectedItem();
        b.append(" held=").append(held == null ? "-" : held.id + "x" + held.size);
        return b.toString();
    }
}
