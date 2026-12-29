"""Verify or refresh compact luma templates from the local game atlas."""
import argparse
import gzip
import json
import io
import math
import struct
import sys
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
BUILD = "3.3.1.74542"
# Ordered by the five bag categories. These are atlas frame IDs, not slots.
FRAMES = (1289119587, 1076638028, 2282930203, 1425972679, 2103055712)


def charm_members():
    # A set can have a different localized title than its members. Use the
    # actual member suffix and never infer one from a position or item ID.
    data = json.loads(gzip.decompress((ROOT / "data/import-catalog.json.gz").read_bytes()))
    members = {}
    other = set()
    for row in data["talisman"]["charm"]:
        if row["quality"] != "Set":
            other.add(row["icon"])
            continue
        title, sep, suffix = row["name"].rpartition("之")
        if not title or not sep or len(suffix) != 2:
            raise ValueError("Unverified charm member")
        if members.setdefault(row["icon"], suffix) != suffix:
            raise ValueError("Ambiguous set artwork")
    if other.intersection(members):
        raise ValueError("Set art shared with a different quality")
    return members


# UITexture frame IDs from the 74542 atlases. The class tab uses the
# 128px art, distinct from character selection and party-frame variants.
ART = {
    # InventoryGrid and Enchant_Item-Box use SelectionRectangleInset (585031).
    "2DUITiled_SelectionHighlight": [2514112120, 1368581419, 3933316525, 2982282938],
    # ButtonNames (59090): l1_xb1, r1_xb1, l2_xb1, r2_xb1.
    "2DUIFontIcons_XB1": [4288280551, 228125613, 4289466472, 229311534],
    "2DUI_ClassIcons": [3701249709, 770678670, 2606136205, 1847844600,
                        3440944301, 465144194, 1197188751, 1349815433],
    "2DUI_MercPortraits": [4012941160, 368947344, 3642488718, 2084470855],
    "2DUI_PaladinOaths_JuggernautOathBG": [850311],
    "2DUI_PaladinOaths_ZealotOathBG": [746137402],
    "2DUI_PaladinOaths_JudicatorOathBG": [1487274736],
    "2DUI_PaladinOaths_ArbiterOathBG": [3127538644],
    "2DUI_DruidSpiritPanel_Icons": [3203525655],
    "2DUI_Rogue_Specializations": [2097220756, 3273279926],
    "2DUI_SpiritbornMechanic": [578057005, 3344963094],
    "2DUI_NecromancerArmy": [1081803986, 2192941945, 3561585885, 672737879],
    "2DUI_RadioButtons_Fancy": [1206385456, 1206787796, 596645597],
    "2DUI_Skills": [3171812288, 2417668967, 2774582907],
    "2DUI_Crafting_transparentElements": [3751650975],
    "2DUI_SkillCategoryIcon": [1777188871, 3047367406, 35213322],
}


def paragon_catalog(write):
    # Same projection as read_build.js. Compare against every class before
    # using a board as evidence, even when the imported build covers only one.
    data = json.loads(gzip.decompress((ROOT / "data/import-catalog.json.gz").read_bytes()))
    paragon = data["paragon"]
    panel = json.loads((ROOT / "data/panel-meta.json").read_text(encoding="utf-8"))
    glyphs = panel["glyphs"]
    index = json.loads((ROOT / "data/panel-index.json").read_text(encoding="utf-8"))
    boards = {}
    for hero in sorted(glyphs):
        nodes = {**paragon["Generic"]["node"], **paragon[hero]["node"]}

        def kind(key):
            if not key:
                return 0
            if key == "Generic_Socket":
                return 5
            if key == "Generic_Gate":
                return 6
            if key.startswith("StartNode"):
                return 7
            rarity = nodes[key]["rarity"]
            return rarity if rarity in (2, 3, 4) else 1

        boards[hero] = {}
        for key, board in paragon[hero]["board"].items():
            grid = [row.split(",") for row in board["data"]]
            if len(grid) != 21 or any(len(row) != 21 for row in grid):
                raise ValueError(f"Invalid paragon board {key}")
            flat = [v for row in grid for v in row]
            cells = [kind(v) for v in flat]
            # Some classes share a layout, and Sorcerer and Necromancer also
            # share starter attributes. Keep each class as a separate candidate.
            position, = [i for i, value in enumerate(cells) if value in (4, 7)]
            frame = nodes[flat[position]]["iconMask"]
            sprite = "cell-" + str(panel["boards"][key]["cells"][position])
            if int(index[sprite][2].rsplit("/", 1)[-1]) != frame:
                raise ValueError(f"Incorrect class artwork {key}")
            attributes = []
            for i, value in enumerate(cells):
                if value != 1:
                    continue
                node = flat[i]
                source_icon = nodes[node]["iconMask"]
                art = panel["boards"][key]["cells"][i]
                if not node.startswith("Generic_Normal_") or int(index[f"cell-{art}"][2].rsplit("/", 1)[-1]) != source_icon:
                    raise ValueError(f"Incorrect normal node {key} {i} {node}")
                attributes.append(art)
            boards[hero][key] = {"name": board["name"], "cells": cells, "art": sprite, "attributes": attributes}
    dest = ROOT / "data/scene-paragon.json"
    raw = json.dumps({"boards": boards, "glyphs": glyphs}, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    if write:
        dest.write_text(raw, encoding="utf-8")
    if dest.read_text(encoding="utf-8") != raw:
        raise ValueError("Board layouts or glyphs differ from the catalog")
    print(f"Verified {sum(map(len, boards.values()))} boards and {len(glyphs)} glyph catalogs")


def mechanic_art(client, refs, frames):
    """Resolve the UI options against the matching class definitions."""
    def meta(group, name):
        return client.meta(client.byname[group, name])

    def number(blob, offset):
        return struct.unpack_from("<I", blob, offset)[0]

    def bind(key, frame, atlas):
        if client.icons[frame][0] != client.byname[44, atlas] or key in refs:
            raise ValueError(f"Invalid or duplicate mechanic {key}")
        refs[key] = frame
        frames.add(frame)

    # Keep the UI definitions as well as the atlas as independent checks.
    for view, ids in {
        "DruidSpirit_Panel": (3203525655,),
        "RogueSpecializations": (2097220756, 3273279926),
        "SpiritbornMechanic": (578057005, 3344963094),
        "PaladinMechanic": (850311, 746137402, 1487274736, 3127538644),
        "NecromancerMechanic": (1081803986, 2192941945, 3561585885, 672737879,
                                 1206385456, 1206787796, 596645597),
        "Skills": (3171812288, 2417668967, 2774582907),
        "Crafting_EnchantItems": (3751650975,),
    }.items():
        panel = meta(46, view)
        for frame in ids:
            if struct.pack("<I", frame) not in panel or frame not in frames:
                raise ValueError(f"Unknown frame {frame} in {view}")

    powers = {value: key for (group, key), value in client.byname.items() if group == 29}
    warlock = meta(74, "Warlock")
    panel = meta(46, "WarlockMechanic")
    # The UI names Mastermind 'Manipulator'. Check both the parent and
    # each child against the class record, independently of guide order.
    for i, (label, start) in enumerate(zip(("Legion", "Vanguard", "Manipulator", "Ritualist"),
                                            (2568, 2640, 2720, 2800))):
        key = powers[number(warlock, 1860 + i * 40)]
        base = panel.index(f"WarlockShardOption_{label}\0".encode())
        bind(key, number(panel, base + (984 if i == 0 else 912)), "2DUI_Warlock")
        for j, suffix in enumerate("ABC"):
            child = powers[number(warlock, start + 24 * j)]
            if child != key + "_" + suffix:
                raise ValueError(f"Incorrect fragment reference for {key}")
            pos = panel.index(f"{label}Fragment{j}\0".encode())
            bind(child, number(panel, pos + (824 if i == 0 else 832)), "2DUI_Warlock")

    paladin = meta(74, "Paladin")
    panel = meta(46, "PaladinMechanic")
    for i, frame in enumerate((3284321678, 1657518779, 270599908, 689114888)):
        key = powers[number(paladin, 1740 + 20 * i)]
        if struct.pack("<I", frame) not in panel:
            raise ValueError(f"Missing oath option {key}")
        bind(key, frame, "2DUI_PaladinOaths_Icons")

    panel = meta(46, "SpiritbornMechanic")
    for animal, frame in (("jaguar", 2032617212), ("eagle", 576266656),
                          ("gorilla", 3632943212), ("centipede", 4251441363)):
        if struct.pack("<I", frame) not in panel:
            raise ValueError(f"Missing choice {animal}")
        for role in ("sun", "moon"):
            bind(animal + "_" + role, frame, "2DUI_SpiritbornMechanic")

    # The three upgrades of a spec share its labelled artwork. The upgrade
    # button, sacrifice button and group name still need separate evidence.
    necro = meta(74, "Necromancer")
    loc = client.loc("NecromancerArmy")
    for i, family in enumerate(("Warrior", "Mage", "Golem")):
        for j in range(3):
            slot = f"{family}Spec{j + 1}"
            token = "NecroArmy_" + slot + "_Icon"
            if not loc[slot + "_LabelIcon"].startswith("{icon:" + token + ","):
                raise ValueError(f"Unexpected artwork for {slot}")
            frame = 0
            for c in token.encode("ascii"):
                frame = (frame * 33 + c) & 0xFFFFFFFF
            anchor = powers[number(necro, 248 + 328 * i + 104 * j)]
            prefix, suffix = anchor.rsplit("_", 1)
            if suffix != "Sacrifice":
                raise ValueError(f"Unexpected sacrifice {anchor}")
            for kind in ("UpgradeA", "UpgradeB", "Sacrifice"):
                key = prefix + "_" + kind
                if struct.pack("<I", client.byname[29, key]) not in necro:
                    raise ValueError(f"Unknown unit choice {key}")
                bind(key, frame, "2DUI_NecromancerArmy_02")


def scene_art(client, write):
    frames = set()
    for name, ids in ART.items():
        atlas = client.byname[44, name]
        for frame in ids:
            if client.icons.get(frame, (None,))[0] != atlas:
                raise ValueError(f"Unknown frame {frame} for {name}")
            frames.add(frame)
    # Power definitions have primary and alternate frame references. Only
    # use verified fields on this build, keyed by the original source id.
    refs = {}
    mechanic_art(client, refs, frames)
    catalog = json.loads(gzip.decompress((ROOT / "data/import-catalog.json.gz").read_bytes()))
    # A plan imported first at runtime cannot define or replace the root
    # artwork used to disambiguate centered controller focus.
    roots = {branch["key"]: branch["rootIcon"] for branch in catalog["warplan"]}
    index = json.loads((ROOT / "data/panel-index.json").read_text(encoding="utf-8"))
    if len(roots) != len(catalog["warplan"]) or any(
            key not in client.icons or f"war-{key}" not in index for key in roots.values()):
        raise ValueError("Unverified War Plan root art")
    root_table = ROOT / "data/scene-war-roots.json"
    raw = json.dumps(roots, sort_keys=True, separators=(",", ":"))
    if write:
        root_table.write_text(raw, encoding="utf-8")
    if root_table.read_text(encoding="utf-8") != raw:
        raise ValueError("War Plan root art differs from client catalog")
    for choice in catalog["expertise"]:
        if choice["char"] not in ("Barbarian", "Rogue", "Druid"):
            continue
        key = choice["key"]
        sno = client.byname[29, key.removeprefix("Power_")]
        definition = client.meta(sno)
        frame = struct.unpack_from("<I", definition, 2880)[0]
        if frame not in client.icons:
            raise ValueError(f"Missing icon for {key}")
        refs[key] = frame
        frames.add(frame)
        if choice["char"] == "Rogue":
            alt = struct.unpack_from("<I", definition, 2892)[0]
            if alt not in client.icons:
                raise ValueError(f"Missing inactive frame for {key}")
            frames.add(alt)
    data = bytearray()
    for frame in sorted(frames):
        image = client.crop(frame)
        if not image.getbbox():
            raise ValueError(f"Empty frame {frame}")
        # These crops are used at small sizes in the overlay. Preserve alpha.
        image.thumbnail((128, 128), Image.Resampling.LANCZOS)
        buf = io.BytesIO()
        image.save(buf, format="WEBP", lossless=True, method=6)
        encoded = buf.getvalue()
        data.extend(struct.pack("<II", frame, len(encoded)))
        data.extend(encoded)
    output = ROOT / "data/scene-art.pack"
    table = ROOT / "data/scene-powers.json"
    raw = json.dumps(refs, sort_keys=True, separators=(",", ":"))
    if write:
        output.write_bytes(data)
        table.write_text(raw, encoding="utf-8")
    if output.read_bytes() != data or table.read_text(encoding="utf-8") != raw:
        raise ValueError("Scene artwork differs from client")
    print(f"Verified {len(frames)} scene icons, {len(refs)} power definitions")


def warplan_status(client, write):
    """Localized node instructions, in the order used by warplan/hover.rs."""
    from PIL import ImageDraw, ImageFont

    # The talent description and notice in ToolTip use localized SansSerif.
    panel = client.meta(client.byname[46, "ToolTip"])
    description = panel.index(b"skill_text_description\0")
    if struct.unpack_from("<II", panel, description + 308) != (1300, 18):
        raise ValueError("Unexpected talent description typeface")
    values = client.loc("UIToolTips")
    states = [values["SkillsInstructionsNotLearned"], values["SkillsInstructionsCannotLearn"]]
    if states != ["尚未学习", "无法习得"]:
        raise ValueError("Unexpected skill instructions")
    bundle = client.files(client.files("vfs-root")["zhCN_Text"])
    font = ImageFont.truetype(io.BytesIO(client.get(bundle["payload/1300"])[32:]), 80)
    masks = bytearray()
    for text in states:
        image = Image.new("L", (320, 80))
        ImageDraw.Draw(image).text((0, 0), text, fill=255, font=font)
        masks.extend(image.resize((48, 12), Image.Resampling.BOX).tobytes())
    path = ROOT / "data/scene-warplan-status.bin"
    if write:
        path.write_bytes(masks)
    if path.read_bytes() != masks:
        raise ValueError("War plan instruction glyphs differ from client")
    print("Verified two war plan instructions")


def mercenary_names(client, write):
    """Name and active-state glyphs in the order of mercenary_panel::PORTRAITS."""
    from PIL import ImageDraw, ImageFont

    panel = client.meta(client.byname[46, "Mercenary"])
    for control in (b"MercTypeName\0", b"MercStatus\0"):
        if struct.unpack_from("<II", panel, panel.index(control) + 372) != (1300, 16):
            raise ValueError(f"Unexpected font in {control!r}")
    labels = []
    for owner, expected in (
        ("ShieldBearer", "拉赫尔"), ("BerserkerCrone", "瓦尔亚纳"),
        ("CursedChild", "奥德金"), ("BountyHunter", "苏波"),
    ):
        actor = "Mercenary_" + owner
        definition = client.meta(client.byname[141, "MercenaryClass_" + owner])
        name = client.loc("Actor_" + actor)["Name"]
        if struct.unpack_from("<I", definition, 24)[0] != client.byname[1, actor] or name != expected:
            raise ValueError(f"Mercenary actor or label changed for {owner}")
        labels.append(name)
    active = client.loc("MercenaryUI")["Status_Mercenary_Active"]
    if active != "激活：":
        raise ValueError("Unexpected active status")
    labels.append(active[:-1])
    bundle = client.files(client.files("vfs-root")["zhCN_Text"])
    font = ImageFont.truetype(io.BytesIO(client.get(bundle["payload/1300"])[32:]), 80)
    masks = bytearray()
    for char in "".join(labels):
        glyph = Image.new("L", (80, 80))
        ImageDraw.Draw(glyph).text((0, 0), char, font=font, fill=255)
        if not glyph.getbbox():
            raise ValueError(f"Missing glyph {char}")
        masks.extend(glyph.resize((12, 12), Image.Resampling.BOX).tobytes())
    path = ROOT / "data/scene-mercenary-names.bin"
    if write:
        path.write_bytes(masks)
    if path.read_bytes() != masks:
        raise ValueError("Mercenary names differ from client")
    print("Verified four mercenary name masks and active status")


def rank_glyphs(client, write):
    # Both SkillRank widgets reference the localized SansSerif font. Store
    # normalized masks for these ranks and the tooltip. No font file is distributed.
    from PIL import ImageDraw, ImageFont
    for name, size in (("SkillTree", 20), ("GenericSkillTree", 30)):
        panel = client.meta(client.byname[46, name])
        widget = panel.index(b"SkillRank\0")
        if struct.unpack_from("<II", panel, widget + 588) != (1300, size):
            raise ValueError(f"Unexpected rank typeface in {name}")
    bundle = client.files(client.files("vfs-root")["zhCN_Text"])
    font = ImageFont.truetype(io.BytesIO(client.get(bundle["payload/1300"])[32:]), 80)
    masks = bytearray()
    for char in "0123456789/":
        image = Image.new("L", (64, 96))
        ImageDraw.Draw(image).text((0, 0), char, fill=255, font=font)
        width = round(font.getlength(char))
        glyph = image.crop((0, 7, width, 74)).resize((10, 16), Image.Resampling.LANCZOS)
        masks.extend(glyph.tobytes())
    path = ROOT / "data/scene-digits.bin"
    if write:
        path.write_bytes(masks)
    if path.read_bytes() != masks:
        raise ValueError("Rank glyphs differ from client")
    # The tooltip may be anywhere on screen. The short item-power label
    # separates equipment from most identically framed non-equipment cards.
    label = Image.new("L", (320, 80))
    ImageDraw.Draw(label).text((0, 0), "物品强度", fill=255, font=font)
    sample = label.resize((56, 14), Image.Resampling.BOX).tobytes()
    path = ROOT / "data/scene-power-label.bin"
    if write:
        path.write_bytes(sample)
    if path.read_bytes() != sample:
        raise ValueError("Item power label differs from client")
    # Before the Paragon unlock the tab label widens and changes colour.
    # Keep the literal words independent of the season's level requirement.
    tabs = bytearray()
    for text in ("技能树", "巅峰", "级"):
        image = Image.new("L", (80 * len(text), 80))
        ImageDraw.Draw(image).text((0, 0), text, fill=255, font=font)
        tabs.extend(image.resize((12 * len(text), 12), Image.Resampling.BOX).tobytes())
    path = ROOT / "data/scene-tree-labels.bin"
    if write:
        path.write_bytes(tabs)
    if path.read_bytes() != tabs:
        raise ValueError("Skill tab labels differ from client")
    print("Verified rank digits, slash, tree tabs and item power label")


def selection_templates(client, write):
    """Single-channel patches at 1440 UI height. No captured pixels or text."""
    raw = bytearray()

    def frame(atlas, key, size, channel):
        if client.icons[key][0] != client.byname[44, '2DUI_' + atlas]:
            raise ValueError(f"Unexpected selection atlas for {key}")
        image = client.crop(key)
        if image.size != size:
            raise ValueError(f"Unexpected selection frame size for {key}")
        if channel == 'A':
            return image.getchannel(channel)
        base = Image.new('RGBA', size, (28, 28, 28, 255))
        return Image.alpha_composite(base, image).getchannel(channel)

    def patch(image, width, height, xs, ys):
        # PIL and the GPU both sample at pixel centres. Resample each axis
        # independently so stretchable centres do not distort corner artwork.
        def axis(size, positions):
            for p in positions:
                p = min(size - 1, max(0, p - 0.5))
                yield int(p), min(int(p) + 1, size - 1), p % 1
        cols = list(axis(image.width, xs))
        rows = list(axis(image.height, ys))
        assert len(cols) == width and len(rows) == height
        px = image.load()
        for y, v, b in rows:
            for x, u, a in cols:
                top = px[x, y] + a * (px[u, y] - px[x, y])
                bottom = px[x, v] + a * (px[u, v] - px[x, v])
                raw.append(round(top + b * (bottom - top)))

    def stretch(p, extent, source, edge, scale):
        if p > extent / 2:
            return source - stretch(extent - p, extent, source, edge, scale)
        if p <= edge * scale:
            return p / scale
        return edge + (p - edge * scale) * (source / 2 - edge) / (extent / 2 - edge * scale)

    # Short selected navigation tab, left and right metal trim only.
    for key, inset in [(2031685356, 6.25), (2628367391, 7.5)]:
        image = frame('MenuNav', key, (28, 64), 'G')
        patch(image, 15, 58, (x + inset + .5 for x in range(15)),
              ((y + .5) * 64 / 60 for y in range(58)))

    # Play button: omit the label, the animated outer glow and transparent corners.
    image = frame('Buttons_sharedElements', 3849321066, (974, 228), 'R')
    for start in (24, 392):
        patch(image, 96, 98,
              (stretch(x + .5, 513, 974, 172, .586) for x in range(start, start + 96)),
              (stretch(y + .5, 146, 228, 98, .589) for y in range(23, 121)))

    # Thin divider over the character model: two rasterisation phases.
    image = frame('Breaklines', 3702611850, (375, 18), 'A')
    for phase in (0, .5):
        patch(image, 57, 11, ((x - 28) / .6 + 187.5 for x in range(57)),
              ((y - 5 + phase) / .61 + 9 for y in range(11)))

    # Clear end of the selected list row. The hover variant competes with
    # selection when a focus border hides the outer part of either frame.
    for key in (2396611276, 2262359647):
        image = frame('Buttons_Medium', key, (878, 190), 'R')
        patch(image, 165, 111,
              (878 - stretch(164.5 - x, 565, 878, 51, .54) for x in range(165)),
              (stretch(y + 1.7, 114.3, 190, 64, .547) for y in range(111)))

    output = ROOT / 'data/scene-selection.bin'
    if write:
        output.write_bytes(raw)
    if output.read_bytes() != raw:
        raise ValueError('Character selection templates differ from client')
    print('Verified character selection tab, play button, divider and row variants')



def disconnect_templates(client, write):
    """Luma + coverage for the modal and two complete localized lines."""
    from PIL import ImageDraw, ImageFilter, ImageFont, ImageOps

    raw = bytearray()

    def add(image):
        buf = io.BytesIO()
        image.convert('LA').save(buf, format='PNG')
        raw.extend(struct.pack('<I', buf.tell()))
        raw.extend(buf.getvalue())

    def frame(atlas, key):
        if client.icons[key][0] != client.byname[44, '2DUI_' + atlas]:
            raise ValueError(f'Unexpected modal atlas for {key}')
        return client.crop(key)

    # Order matches the renderer in character_class/disconnect.rs. Keep the
    # original edges, including alpha, for rounding at non-integral scales.
    for key in (2594863749, 2595151349, 4042875976, 3301228823, 1573628842):
        add(frame('Frames_Modal', key))
    for atlas, key, background in (
        ('Social_Icons_transparentElements_sharedElements', 3579511171, 168),
        ('Buttons_sharedElements', 1372293584, 27),
    ):
        art = frame(atlas, key)
        add(Image.alpha_composite(Image.new('RGBA', art.size, (background,) * 3 + (255,)), art))

    bundle = client.files(client.files('vfs-root')['zhCN_Text'])
    loc = client.loc('H2OLayout')
    for key, sno, blur, expected in (
        ('DisconnectTitle', 1302, .8, (689, 95)),
        ('DisconnectText', 1300, 1.6, (1888, 94)),
    ):
        font = ImageFont.truetype(io.BytesIO(client.get(bundle[f'payload/{sno}'])[32:]), 100)
        line = Image.new('L', (2400, 200))
        ImageDraw.Draw(line).text((0, 0), loc[key], font=font, fill=255)
        line = line.crop(line.getbbox())
        if line.size != expected:
            raise ValueError(f'Unexpected glyph layout for {key}')
        # Leave space for the antialiased edges. No fonts or captures are stored.
        add(ImageOps.expand(line, 10).filter(ImageFilter.GaussianBlur(blur)))

    path = ROOT / 'data/scene-disconnect.pack'
    if write:
        path.write_bytes(raw)
    if path.read_bytes() != raw:
        raise ValueError('Disconnect templates differ from client')
    print('Verified modal frames, button and localized disconnect lines')



def hud_templates(client, write):
    names = {i: name for group, i, name in client.t if group == 44}
    raw = bytearray()
    for key, atlas, size in (
        (1453024212, "2DUI_ActionBar", (494, 486)),
        (3954510794, "2DUI_ActionBar", (430, 422)),
        (840142768, "2DUI_ActionBar", (459, 346)),
        (836901572, "2DUI_ActionBar_CoOp", (460, 344)),
        (3023194180, "2DUIMinimap", (500, 401)),
        (1855465872, "2DUI_ActionBar", (400, 400)),  # HealthBallFortified/FortifiedBase
        (542698940, "2DUI_ActionBar", (134, 154)),  # Template_SkillSlotFraming/slot_frame
        (3082241381, "2DUI_ActionBar", (16, 158)),  # slot_separator
        (3722428390, "2DUI_ActionBar", (364, 386)),  # PlayerLeft ManaBallFrame
    ):
        art = client.crop(key)
        if names[client.icons[key][0]] != atlas or art.size != size:
            raise ValueError(f"Unexpected HUD texture {key}")
        if key == 840142768:
            art = art.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
        image = io.BytesIO()
        art.convert("LA").save(image, format="PNG")
        raw.extend(struct.pack("<I", image.tell()))
        raw.extend(image.getvalue())
    path = ROOT / "data/scene-hud.pack"
    if write:
        path.write_bytes(raw)
    if path.read_bytes() != raw:
        raise ValueError("HUD textures changed")
    print("Verified action bar, skill rails, normal and fortified globes and minimap parchment")


def attribute_bullet(client, write):
    # Inline font icon in ItemTooltipTemplate (49777), not a fixed window.
    art = client.crop(2627966652)
    if (client.icons[2627966652][0] != client.byname[44, "2DUIFontIcon"] or
            art.size != (14, 14) or
            client.loc("UIFontIcons")["ItemTooltipAttributeBullet"] != "{icon:AttributeBullet, .8}"):
        raise ValueError("Unexpected ItemTooltipAttributeBullet")
    raw = art.getchannel("A").tobytes()
    path = ROOT / "data/scene-attribute-bullet.bin"
    if write:
        path.write_bytes(raw)
    if path.read_bytes() != raw:
        raise ValueError("Attribute bullet does not match client")
    print("Verified native attribute bullet alpha")


def skill_drawer_templates(client, write):
    """Keep the native alpha on Skills_Header and the untinted Legend top edge."""
    raw = bytearray()
    for key, atlas, size in (
        (2814133791, "2DUI_ListBanner_02", (879, 98)),
        (2435722004, "2DUI_MenuNav_sharedElements", (480, 130)),
    ):
        art = client.crop(key)
        if client.icons[key][0] != client.byname[44, atlas] or art.size != size:
            raise ValueError(f"Unexpected skill control {key}")
        image = io.BytesIO()
        art.convert("LA").save(image, format="PNG")
        raw.extend(struct.pack("<I", image.tell()))
        raw.extend(image.getvalue())
    path = ROOT / "data/scene-skill-controls.pack"
    if write:
        path.write_bytes(raw)
    if path.read_bytes() != raw:
        raise ValueError("Skill tree header or Legend changed")
    print("Verified skill assignment header and Legend")


def whisper_templates(client, write):
    names = {i: name for group, i, name in client.t if group == 44}
    raw = bytearray()
    for key, atlas, size in (
        (139631730, "2DUI_WorldPVP", (600, 60)),
        (2257518249, "2DUIMinimapIcons_sharedElements", (100, 100)),
    ):
        art = client.crop(key)
        if names[client.icons[key][0]] != atlas or art.size != size:
            raise ValueError(f"Unexpected Whisper texture {key}")
        raw.extend(art.convert("RGBA").tobytes())
    path = ROOT / "data/scene-whispers.bin"
    if write:
        path.write_bytes(raw)
    if path.read_bytes() != raw:
        raise ValueError("Whisper textures changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client", type=Path, required=True)
    parser.add_argument("--write", action="store_true")
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--mercenary-names-only", action="store_true")
    scope.add_argument("--warplan-status-only", action="store_true")
    args = parser.parse_args()
    header, *rows = (args.client / ".build.info").read_text().splitlines()
    fields = [column.split("!")[0] for column in header.split("|")]
    active = next(row.split("|") for row in rows if row.split("|")[1] == "1")
    if active[fields.index("Version")] != BUILD:
        raise ValueError(f"Expected game client {BUILD}")
    sys.path.insert(0, str(ROOT / "experiments/build-planner"))
    sys.argv = [sys.argv[0], str(args.client)]
    import client_archive as client

    if not args.mercenary_names_only:
        warplan_status(client, args.write)
    if args.warplan_status_only:
        return
    mercenary_names(client, args.write)
    if args.mercenary_names_only:
        return
    selection_templates(client, args.write)
    disconnect_templates(client, args.write)
    hud_templates(client, args.write)
    skill_drawer_templates(client, args.write)
    attribute_bullet(client, args.write)
    whisper_templates(client, args.write)
    rank_glyphs(client, args.write)
    paragon_catalog(args.write)
    scene_art(client, args.write)
    atlas = client.byname[44, "2DUI_InventoryTabIcons"]
    templates = bytearray()
    for frame in FRAMES:
        if client.icons[frame][0] != atlas:
            raise ValueError(f"Unexpected atlas for {frame}")
        icon = client.crop(frame)
        if not icon.getbbox() or icon.size != (102, 102):
            raise ValueError(f"Invalid icon {frame}")
        image = Image.alpha_composite(Image.new("RGBA", icon.size, (55, 55, 55, 255)), icon)
        templates.extend(image.convert("L").resize((17, 17), Image.Resampling.BOX).tobytes())
    # Small tabs are stretched by the UI, with dynamic text on top. Keep
    # the centre-band colour of each material, independent of the label.
    for frame in (1709858275, 693534691):
        if client.icons[frame][0] != client.byname[44, "2DUI_SmallTabs"]:
            raise ValueError(f"Unexpected tab atlas for {frame}")
        tab = client.crop(frame)
        w, h = tab.size
        centre = tab.crop((w // 8, h // 3, w * 7 // 8, h * 2 // 3))
        templates.extend(centre.convert("RGB").resize((1, 1), Image.Resampling.BOX).tobytes())
    # The stone rings are partly covered by equipped charms. Keep only
    # two separate pieces of the bronze wheel and the central lock glyph.
    extra = bytearray()
    for key, atlas, size, boxes in (
        (3261546786, "2DUI_Talisman_NonAlpha", (864, 802),
         [(355, 79, 475, 119), (695, 267, 759, 331)]),
        (2243541645, "2DUI_Talisman", (192, 235), [(79, 95, 115, 143)]),
    ):
        if client.icons[key][0] != client.byname[44, atlas]:
            raise ValueError(f"Unexpected talisman atlas for {key}")
        art = client.crop(key).getchannel("G").resize(size, Image.Resampling.LANCZOS)
        for box in boxes:
            extra.extend(art.crop(box).resize((20, 16), Image.Resampling.BOX).tobytes())
    # The input focus is a near-white outline. Neighboring green set auras
    # and gold comparison corners must not activate a wheel tooltip.
    for key, cy in ((2720020057, 124.5), (1924455772, 127.5)):
        if client.icons[key][0] != client.byname[44, "2DUI_Talisman"]:
            raise ValueError(f"Incorrect focus atlas for {key}")
        image = client.crop(key)
        if image.size != (168, 256):
            raise ValueError(f"Unexpected socket border {key}")
        opaque = []
        for y in range(256):
            for x in range(168):
                r, g, b, a = image.getpixel((x, y))
                if a:
                    opaque.append((x - 83.5, y - cy, a * min(r, g, b), x, y))
        for i in range(48):
            angle = (i + 0.5) * math.pi / 24
            co, si = math.cos(angle), math.sin(angle)
            _, neg_y, neg_x = max((light - abs(u * si - v * co) * 90, -y, -x)
                          for u, v, light, x, y in opaque
                          if abs(u * si - v * co) < 2 and u * co + v * si > 40)
            extra.extend((-neg_x, -neg_y))
    wheel = ROOT / "data/scene-wheel.bin"
    if args.write:
        wheel.write_bytes(extra)
    if wheel.read_bytes() != extra:
        raise ValueError("Wheel ornament and lock templates differ from client")
    # Packed panel artwork is the client crop. Verify every referenced ID
    # exists in the installed build before recording the association.
    charms = charm_members()
    index = json.loads((ROOT / "data/panel-index.json").read_text(encoding="utf-8"))
    for frame in charms:
        if frame not in client.icons or f"talisman-{frame}" not in index:
            raise ValueError(f"Missing set artwork {frame}")
    members = ROOT / "data/scene-charms.json"
    raw = json.dumps(charms, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    if args.write:
        members.write_text(raw, encoding="utf-8")
    if members.read_text(encoding="utf-8") != raw:
        raise ValueError("Charm members differ from catalog")
    output = ROOT / "data/scene-anchors.bin"
    if args.write:
        output.write_bytes(templates)
    if output.read_bytes() != templates:
        raise ValueError("Scene anchors differ from client")
    print(f"{BUILD}: verified {len(FRAMES)} inventory tabs, wheel and focus, {len(charms)} set icons")


if __name__ == "__main__":
    main()
