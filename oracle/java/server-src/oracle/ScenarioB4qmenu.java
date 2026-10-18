package oracle;

/**
 * Variant "b4qmenu" (B4): a player with a chest window open changes dimension. A chest stands two blocks away, the client opens it, a
 * portal block is set in the player's cell: {@code PlayerManager.changeDimension} does not close the window ({@code sendPlayerInfo}
 * sends the PLAYER menu's contents), the first tick in the Nether finds {@code canInteractWith} false (the chest is in the overworld,
 * the player's coordinates are divided by 8) and closes it. The client closes window 1 later on, and walks back through the portal.
 */
final class ScenarioB4qmenu extends ScenarioB4q {
    void debug(Ctx c, int t) throws Exception {
        if (bx == 0 && by == 0) return;
        net.minecraft.block.entity.BlockEntity be = c.server.worlds[0].getBlockEntity(bx + 2, by, bz);
        if (be instanceof net.minecraft.block.entity.ChestBlockEntity) {
            net.minecraft.block.entity.ChestBlockEntity ch = (net.minecraft.block.entity.ChestBlockEntity) be;
            c.lines.add("lid i:" + t + " f:" + f(ch.animationProgress) + " f:" + f(ch.lastAnimationProgress) + " i:" + ch.viewerCount);
        }
    }

    boolean owTick(Ctx c, int i) throws Exception {
        if (i == 3) put(c, 0, bx + 2, by, bz, 54, 0, 3);
        if (i == 8) PlayerProbe.queue(c.conn, c.lines, c.i, PlayerProbe.use(bx + 2, by, bz, 4, -1, 0, 0, 0.0F, 0.5F, 0.5F));
        return false;
    }

    boolean otherTick(Ctx c, int dim) throws Exception {
        if (hops == 1 && since == 20) PlayerProbe.queue(c.conn, c.lines, c.i, new net.minecraft.network.packet.CloseInventoryMenuPacket(1));
        return false;
    }
}
