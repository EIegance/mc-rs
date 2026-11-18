"""The look / seam rigs pin the player's body to a scripted camera pose every tick (bench.rs `next_pose`, no-clip, flying).

A SURVIVAL body has no flight on the server: the server moves it by the packet, sees the box blocked by the terrain between the old and the new place
(or the error of the move above 0.25 blocks: `handler.rs` "moved wrongly") and teleports it back to the last good spot. The client then jumps between
the spawn and the pose every few ticks: the LOD plan's camera flips by hundreds of blocks, its mesh queue is cancelled and made again at every flip
(about 250k mesh jobs in 2400 ticks, "waiting" never reaches 0: lodint-shots Part 5 look gap 3), and the real chunks at the pose are never sent.
In creative mode the server lets the pinned body stand where it is. So the rigs make the copied world's player creative (`GameType`, `playerGameType`
of level.dat); `MC_RIG_SURVIVAL=1` keeps the world as it is.
"""
import gzip
import os
from pathlib import Path

# (NBT: tag id 3 = int, name length, name; the value is the 4 bytes after it)
_KEYS = (bytes([3, 0, 8]) + b"GameType", bytes([3, 0, 14]) + b"playerGameType")


def make_creative(raw: bytes) -> bytes:
    """The uncompressed level.dat with the world's and the player's game mode set to 1 (creative); a tag that is not there is left out."""
    d = bytearray(raw)
    for key in _KEYS:
        i = d.find(key)
        if i >= 0:
            j = i + len(key)
            d[j:j + 4] = (1).to_bytes(4, "big")
    return bytes(d)


def creative_world(save: Path) -> bool:
    """Makes `<save>/level.dat` creative (unless `MC_RIG_SURVIVAL` is set); whether it was changed."""
    f = Path(save) / "level.dat"
    if os.environ.get("MC_RIG_SURVIVAL") or not f.exists():
        return False
    f.write_bytes(gzip.compress(make_creative(gzip.decompress(f.read_bytes()))))
    return True
