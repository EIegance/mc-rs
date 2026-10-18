package oracle;

import java.util.ArrayList;
import java.util.List;

import net.minecraft.network.packet.Packet;
import net.minecraft.network.packet.PlayerMovePacket;

/**
 * Variant "endcreative2" (P6-10): as "endcreative" (a creative player walks into an end portal block of the overworld) with a client that
 * ANSWERS the teleports, as the vanilla client does ({@code ClientPlayNetworkHandler.handlePlayerMove}: it moves its player to the packet's
 * place and sends the packet back with its own box and eyes). The probe hears every packet the server sends the connection; from the arrival
 * in the End on, the first position packet it hears puts the client on the platform; each position packet it hears is answered (all of them) the tick
 * after (the position and angles of its player, not on the ground); after that it stands on the obsidian (a position packet every 20 ticks,
 * the flag packet in between), as {@code sendMotionUpdates} sends. Until the first teleport is heard it falls from the overworld
 * coordinates like "endcreative"'s client.
 */
final class ScenarioEndcreative2 extends ScenarioEndcreative {
    final List<Packet> heard = new ArrayList<Packet>();
    boolean tapped;
    boolean known;
    double ex, ey, ez;
    float eyaw, epitch;
    int sinceSent;

    void script(Ctx c) throws Exception {
        if (!tapped) {
            c.conn.tap = new java.util.function.Consumer<Packet>() {
                public void accept(Packet p) {
                    heard.add(p);
                }
            };
            tapped = true;
        }
        // (what the server sent before the arrival in the End is of no interest: the client acts on the End's packets only)
        if (c.p.dimension != 1) heard.clear();
        super.script(c);
    }

    void endStep(Ctx c, int since) throws Exception {
        boolean teleported = false;
        for (Packet p : new ArrayList<Packet>(heard)) {
            if (p instanceof PlayerMovePacket.PositionAndAngles) {
                PlayerMovePacket.PositionAndAngles t = (PlayerMovePacket.PositionAndAngles) p;
                // (the server writes the feet in `y` and the eyes in `minY`)
                ex = t.x;
                ey = t.y;
                ez = t.z;
                eyaw = t.yaw;
                epitch = t.pitch;
                known = true;
                teleported = true;
                // (every position packet is answered, as the vanilla client does)
                PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(ex, ey, ey + 1.62, ez, eyaw, epitch, false));
            }
        }
        heard.clear();
        if (!known) {
            super.endStep(c, since);
            return;
        }
        if (teleported) {
            sinceSent = 0;
            return;
        }
        sinceSent++;
        if (sinceSent >= 20) {
            PlayerProbe.queue(c.conn, c.lines, c.i, new PlayerMovePacket.PositionAndAngles(ex, ey, ey + 1.62, ez, eyaw, epitch, true));
            sinceSent = 0;
        } else {
            java.io.ByteArrayOutputStream bo = new java.io.ByteArrayOutputStream();
            new java.io.DataOutputStream(bo).writeBoolean(true);
            Packet mv = new PlayerMovePacket();
            mv.read(new java.io.DataInputStream(new java.io.ByteArrayInputStream(bo.toByteArray())));
            PlayerProbe.queue(c.conn, c.lines, c.i, mv);
        }
    }
}
