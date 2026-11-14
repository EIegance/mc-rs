# Fallbacks: what is protected when you roll back

Every new block, item and entity of this game has a stand-in that older or vanilla clients are sent, and every saved world remembers the new things even if an
older build opens it.

- **A world rolled back to an older build keeps everything.** New blocks, items, chests full of new items, your inventory, paintings and villager data stay
  in the world file untouched. The older build shows the new blocks as unbreakable "unknown" cubes and the new items as "Unknown item"; it never crashes on them,
  and when you go back to the newer build every one of them is exactly as you left it.
- **Older clients on a newer server** (and vanilla 1.6.4 clients) are sent the closest vanilla block, item or mob instead (a stonecutter as stone bricks, an
  observer as a dispenser, new mobs as the nearest vanilla one, or not shown at all). They are never kicked for it.
- **A newer client on an older server** draws what the server does not know as the "unknown" cube / icon.
- **The floor.** Builds from before this feature panic on new ids and lose new items: do not roll a world back to one of those. The first build that contains the
  fallbacks is the **rollback floor**; any build from it onward is a safe rollback target (the Server Manager's rollback list warns below it).
- **Limit.** An older build keeps the new things but cannot use them: a rolled-back server cannot break, push or use the unknown blocks, and new entities are
  kept but not shown or simulated until the newer build returns.
