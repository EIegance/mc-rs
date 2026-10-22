package screens;

import java.lang.reflect.Field;
import java.util.Properties;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GameGui;
import net.minecraft.entity.living.attribute.EntityAttributes;
import net.minecraft.entity.living.effect.StatusEffect;
import net.minecraft.entity.living.effect.StatusEffectInstance;
import net.minecraft.entity.living.player.HungerManager;
import net.minecraft.entity.living.player.PlayerEntity;
import net.minecraft.item.ItemStack;
import oracle.Names;

/**
 * GUI-AUDIT: SceneShot's {@code hudstate=<k>:<v>;...} (survival worlds): what the player has that the status bars, the experience bar, the
 * name of the held item and the overlay message of {@code GameGui} show, pinned after every client tick (the frame is drawn from it).
 * Keys: health:f, lasthealth:f, invuln:n, maxhealth:f, absorb:f, food:n, lastfood:n, sat:f, armor:h/c/l/b (item ids, 0 = none),
 * air:n, xp:progress/level, effect:id/amplifier (once), name:ticks (the held item's name popup), overlay:text/tinted(0|1)/cooldown,
 * hotbar:slot/id/count/damage (client-side stacks), sel:slot, hunger-free keys are ignored. The Rust client reads the same string in
 * {@code Game::set_scene_hud}.
 */
final class HudState {
    private HudState() {
    }

    private static boolean scoreboardDone;

    /** scoreboard=<objective>/<display name>/<slot>/<owner>:<score>/...;team=<name>/<prefix>/<suffix>/<member>...: the client world's scoreboard, once. */
    private static void scoreboard(Minecraft mc, String spec) {
        net.minecraft.scoreboard.Scoreboard sb = mc.world.getScoreboard();
        for (String item : spec.split(";")) {
            item = item.trim();
            if (item.isEmpty()) {
                continue;
            }
            if (item.startsWith("team=")) {
                String[] f = item.substring(5).split("/");
                net.minecraft.scoreboard.team.Team t = sb.addTeam(f[0]);
                t.setDisplayName(f[0]);
                t.setPrefix(f[1]);
                t.setSuffix(f[2]);
                for (int i = 3; i < f.length; i++) {
                    sb.addMemberToTeam(f[i], t);
                }
                continue;
            }
            String[] f = item.split("/");
            net.minecraft.scoreboard.ScoreboardObjective o = sb.createObjective(f[0], net.minecraft.scoreboard.criterion.ScoreboardCriterion.DUMMY);
            o.setDisplayName(f[1]);
            sb.setDisplayObjective(Integer.parseInt(f[2]), o);
            for (int i = 3; i < f.length; i++) {
                String[] kv = f[i].split(":");
                sb.getScore(kv[0], o).set(Integer.parseInt(kv[1]));
            }
        }
    }

    private static boolean listDone;

    /** plist=<max>;<name>:<ping>;...: the player list with its key held (the first name is the player itself, which the network handler has). */
    private static void playerList(Minecraft mc, String spec) {
        String[] f = spec.split(";");
        net.minecraft.client.network.handler.ClientNetworkHandler h = mc.player.networkHandler;
        h.maxPlayerCount = Integer.parseInt(f[0].trim());
        if (!listDone) {
            listDone = true;
            for (int i = 2; i < f.length; i++) {
                net.minecraft.client.network.PlayerInfo info = new net.minecraft.client.network.PlayerInfo(f[i].split(":")[0].trim());
                h.onlinePlayers.add(info);
            }
        }
        for (int i = 1; i < f.length; i++) {
            ((net.minecraft.client.network.PlayerInfo) h.onlinePlayers.get(i - 1)).ping = Integer.parseInt(f[i].split(":")[1].trim());
        }
        mc.options.playerListKey.pressed = true;
    }

    static void apply(Minecraft mc, Properties scene) throws Exception {
        if (scene.getProperty("plist") != null && mc.player != null) {
            playerList(mc, scene.getProperty("plist"));
        }
        if (!scoreboardDone && scene.getProperty("scoreboard") != null && mc.world != null) {
            scoreboardDone = true;
            scoreboard(mc, scene.getProperty("scoreboard"));
        }
        String spec = scene.getProperty("hudstate");
        if (spec == null || mc.player == null) {
            return;
        }
        PlayerEntity p = mc.player;
        GameGui gui = mc.gui;
        // (the jitters of the hearts and the food seed from GameGui.ticks: pinned, as the Rust side does)
        Names.field(GameGui.class, "ticks").setInt(gui, 100);
        for (String kv : spec.split(";")) {
            kv = kv.trim();
            if (kv.isEmpty()) {
                continue;
            }
            String[] f = kv.split(":", 2);
            String[] v = f.length > 1 ? f[1].split("/") : new String[0];
            switch (f[0]) {
                case "health":
                    p.setHealth(Float.parseFloat(v[0]));
                    break;
                case "lasthealth":
                    p.prevHealth = Float.parseFloat(v[0]);
                    break;
                case "invuln":
                    p.invulnerableTimer = Integer.parseInt(v[0]);
                    break;
                case "maxhealth":
                    p.getAttribute(EntityAttributes.MAX_HEALTH).setBase(Double.parseDouble(v[0]));
                    break;
                case "absorb":
                    p.setAbsorption(Float.parseFloat(v[0]));
                    break;
                case "food": {
                    HungerManager h = p.getHungerManager();
                    Names.field(HungerManager.class, "foodLevel").setInt(h, Integer.parseInt(v[0]));
                    break;
                }
                case "lastfood":
                    Names.field(HungerManager.class, "lastFoodLevel").setInt(p.getHungerManager(), Integer.parseInt(v[0]));
                    break;
                case "sat":
                    Names.field(HungerManager.class, "saturationLevel").setFloat(p.getHungerManager(), Float.parseFloat(v[0]));
                    break;
                case "armor":
                    for (int i = 0; i < 4; i++) {
                        int id = Integer.parseInt(v[i]);
                        // (armor[3] is the helmet, armor[0] the boots; the scene lists helmet first)
                        p.inventory.armor[3 - i] = id == 0 ? null : new ItemStack(id, 1, 0);
                    }
                    break;
                case "air":
                    p.setBreath(Integer.parseInt(v[0]));
                    break;
                case "xp":
                    p.xpProgress = Float.parseFloat(v[0]);
                    p.xpLevel = Integer.parseInt(v[1]);
                    break;
                case "effect": {
                    int id = Integer.parseInt(v[0]);
                    StatusEffectInstance e = p.getEffectInstance(StatusEffect.BY_ID[id]);
                    if (e == null) {
                        e = new StatusEffectInstance(id, 100000, v.length > 1 ? Integer.parseInt(v[1]) : 0);
                        e.setPermanent(true);
                        p.addStatusEffect(e);
                    }
                    break;
                }
                case "hotbar":
                    p.inventory.items[Integer.parseInt(v[0])] = new ItemStack(Integer.parseInt(v[1]), Integer.parseInt(v[2]), Integer.parseInt(v[3]));
                    break;
                case "sel":
                    p.inventory.selectedSlot = Integer.parseInt(v[0]);
                    break;
                case "name": {
                    Names.field(GameGui.class, "itemSelectedTimer").setInt(gui, Integer.parseInt(v[0]));
                    Field sel = Names.field(GameGui.class, "selectedItem");
                    sel.set(gui, p.inventory.getSelectedItem());
                    break;
                }
                case "overlay": {
                    Names.field(GameGui.class, "overlayMessage").set(gui, v[0]);
                    Names.field(GameGui.class, "overlayMessageTinted").setBoolean(gui, v.length > 1 && v[1].equals("1"));
                    Names.field(GameGui.class, "overlayMessageCooldown").setInt(gui, Integer.parseInt(v[2]));
                    break;
                }
                default:
                    throw new IllegalArgumentException("HudState: unknown key " + kv);
            }
        }
    }
}
