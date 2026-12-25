"""Verify action bar features against the installed client. No screenshots required."""
import argparse
import json
import struct
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
BUILD = "3.3.1.74542"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client", required=True, type=Path)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    rows = (args.client / ".build.info").read_text().splitlines()
    fields = [h.split("!")[0] for h in rows[0].split("|")]
    active = next(r.split("|") for r in rows[1:] if r.split("|")[1] == "1")
    if active[fields.index("Version")] != BUILD:
        raise ValueError("Recheck Power icon references for this build")

    sys.path.insert(0, str(ROOT / "experiments/build-planner"))
    sys.argv = [sys.argv[0], str(args.client)]
    import client_archive as client

    powers = {r["id"]: (r["char"], r["icon"]) for r in
              json.loads((ROOT / "data/skills_zhCN.json").read_bytes())}
    # Summon and Command are separate actions, even for the same demon.
    for kind in ("Legion", "Mastermind", "Vanguard", "Ritualist"):
        sno = client.byname[29, f"Warlock_Summon_{kind}_Demon"]
        powers[sno] = ("Warlock", None)
    names = {i: name for g, i, name in client.t if g == 44}
    features = {}
    for sno, (hero, icon) in sorted(powers.items()):
        power = client.meta(sno)
        if icon is not None and struct.unpack_from("<I", power, 2880)[0] != icon:
            raise ValueError(f"Unexpected base icon for Power {sno}")
        atlas = "2DUI_Skills_" + ("Sorceress" if hero == "Sorcerer" else hero)
        # Base and modifier records reference four frame IDs.
        # Use the fourth (bar artwork), only when all four references agree.
        next_offset = 2880
        for off in range(2880, len(power) - 15, 4):
            ids = struct.unpack_from("<4I", power, off)
            if off < next_offset or ids[0] not in client.icons:
                continue
            texture, _ = client.icons[ids[0]]
            if names[texture] not in (atlas, atlas + "_sharedElements"):
                continue
            if len(set(ids)) != 4 or not all(
                    u in client.icons and names[client.icons[u][0]] in (atlas, atlas + "_sharedElements")
                    for u in ids):
                continue
            next_offset = off + 16
            frame = ids[3]
            if frame in features:
                if features[frame][0] != hero:
                    raise ValueError(f"Ambiguous frame {frame}")
                continue
            im = client.crop(frame).convert("L")
            w, h = im.size
            # Sample the central 65/77 of the art, excluding the slot border.
            box = (6*w/77, 6*h/77, 71*w/77, 71*h/77)
            pixels = im.resize((16, 16), Image.Resampling.BOX, box).tobytes()
            if max(pixels) == min(pixels):
                raise ValueError(f"Empty frame {frame}")
            features[frame] = (hero, sno, pixels)
        if not any(owner == sno for _, owner, _ in features.values()):
            raise ValueError(f"No bar frame for {sno}")
    data = b"".join(hero.encode().ljust(12, b"\0") + struct.pack("<II", sno, frame) + pixels
                    for frame, (hero, sno, pixels) in sorted(features.items()))
    path = ROOT / "data/scene-skills.bin"
    if args.write:
        path.write_bytes(data)
    if path.read_bytes() != data:
        raise ValueError("Action bar features differ")
    print(BUILD, len(powers), "powers,", len(features), "frames")


if __name__ == "__main__":
    main()
