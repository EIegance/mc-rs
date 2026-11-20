"""lodlook2_crop.py: crops / side-by-side sheets of lod-look-2 pictures.
    python -I tools/scripts/lodlook2_crop.py crop IN OUT x0 y0 x1 y1 [scale]
    python -I tools/scripts/lodlook2_crop.py pair A B OUT x0 y0 x1 y1 [scale]   (A over B)
"""
import site
import sys

sys.path.append(site.getusersitepackages())
from PIL import Image  # noqa: E402


def crop(path, box, scale):
    im = Image.open(path).convert("RGB").crop(box)
    return im.resize((im.width * scale, im.height * scale), Image.NEAREST) if scale != 1 else im


def main(a):
    if a[0] == "crop":
        box = tuple(int(v) for v in a[3:7])
        crop(a[1], box, int(a[7]) if len(a) > 7 else 1).save(a[2])
    else:
        box = tuple(int(v) for v in a[4:8])
        sc = int(a[8]) if len(a) > 8 else 1
        top, bot = crop(a[1], box, sc), crop(a[2], box, sc)
        out = Image.new("RGB", (top.width, top.height * 2 + 6), (255, 0, 255))
        out.paste(top, (0, 0))
        out.paste(bot, (0, top.height + 6))
        out.save(a[3])


main(sys.argv[1:])
