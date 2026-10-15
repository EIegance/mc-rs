import java.io.*;
import java.util.*;

public class PropOrder {
    public static void main(String[] a) throws Exception {
        String[] keys = {
            "online-mode", "server-ip", "spawn-animals", "spawn-npcs", "pvp", "allow-flight", "texture-pack", "motd", "force-gamemode",
            "player-idle-timeout", "difficulty", "generate-structures", "gamemode", "server-port", "level-name", "level-seed",
            "level-type", "generator-settings", "max-build-height", "enable-query", "enable-rcon", "hardcore", "allow-nether",
            "spawn-monsters", "snooper-enabled", "enable-command-block", "spawn-protection", "op-permission-level", "view-distance",
            "max-players", "white-list"
        };
        Properties p = new Properties();
        StringBuilder sb = new StringBuilder();
        for (int n = 1; n <= keys.length; n++) {
            p.setProperty(keys[n - 1], n == 8 ? " A=B: café #1\\" : "v" + n);
            if (n == 8 || n == 9 || n == 17 || n == 21 || n == 31) {
                sb.append(n).append(":");
                for (Enumeration<?> e = p.keys(); e.hasMoreElements();) sb.append(' ').append(e.nextElement());
                sb.append('\n');
            }
        }
        System.out.print(sb);
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        p.store(bo, "Minecraft server properties");
        System.out.println("-----");
        System.out.print(bo.toString("ISO-8859-1"));
    }
}
