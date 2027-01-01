"""Check the offline acquisition labels against the current client and import catalog."""
import argparse
import gzip
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "data"
OUTPUT = DATA / "equipment-sources.json"
BUILD = 74542

# External dropBoss keys -> exact client StringList keys. WorldDrop is not a boss.
LAIRS = {
    "Andariel": "Andariel", "Beast in Ice": "BeastInIce", "Butcher": "Butcher",
    "Duriel": "Duriel", "Grigoire": "PenitentKnight", "Harbinger of Hatred": "Harbinger",
    "Lord Zir": "Zir", "Urivar": "Urivar", "Varshan": "Varshan",
}


# Independently checked non-boss pool (S16). Do not classify the remaining
# legacy records by the absence of dropBoss. References are in docs/game-data.md.
WORLD_ITEMS = {
    "2HAxe_Unique_Generic_001", "Chest_Unique_Generic_104", "1HFocus_Unique_Generic_001",
    "Gloves_Unique_Generic_006", "Gloves_Unique_Rogue_101", "Helm_Unique_Generic_005",
    "2HMace_Unique_Generic_001", "2HPolearm_Unique_Generic_002", "Ring_Unique_Generic_108",
    "1HSword_Unique_Generic_103",
}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def generate(client):
    sys.path.insert(0, str(ROOT / "experiments/build-planner"))
    sys.argv = [sys.argv[0], str(client)]
    import client_archive as game

    catalog = json.loads(gzip.decompress((DATA / "import-catalog.json.gz").read_bytes()))
    check(game.cfg["build-name"] == "74542_Win64Client_3_3_1" and catalog["build"] == BUILD,
          "Review the current season's rewards before changing the build")
    places = {}
    for key, suffix in LAIRS.items():
        label = game.loc("Quest_Bounty_Boss_Tier3_" + suffix)["Name"]
        check(label.startswith("巢穴："), key)
        places[key] = label.removeprefix("巢穴：")
    places["Astaroth"] = game.loc("Actor_astaroth_boss")["Name"]
    places["The Infernal Hordes"] = game.loc("GenericSkillTree_Warplans_InfernalHordes")["Name"]

    groups = {}
    seen = set()

    def add(row, group, zh, en):
        sno, key = row["id"], row["key"]
        if group == 104:
            check(key.startswith("Affix_"), key)
            key = key.removeprefix("Affix_")
        check(game.byname.get((group, key)) == sno and (group, sno) not in seen, key)
        seen.add((group, sno))
        kind = "Item" if group == 73 else "Affix"
        groups.setdefault((kind, zh, en), {})[key] = sno

    for row in catalog["uniqueItem"]:
        directed = [key for key in row.get("dropBoss", []) if key != "WorldDrop"]
        if directed:
            names = "、".join(places[key] for key in directed)
            english = " / ".join(directed)
            add(row, 73, "定向掉落 · " + names, "Target farm · " + english)
        elif row.get("dropBoss") == ["WorldDrop"] or row["key"] in WORLD_ITEMS:
            add(row, 73, "世界掉落", "World drop")
        elif row.get("isRuneword"):
            # The 3.3.1 hotfix disabled the prior season's crafted Runewords.
            add(row, 73, "符文之语 · 本赛季已停用", "Runeword · Disabled this season")
        elif row["key"] == "OPAL_Amulet_Unique_Generic_100":
            boss = game.loc("Actor_S15_Opal_Boss")["Name"]
            add(row, 73, "定向掉落 · " + boss, "Target farm · Moophisto")
        elif row["key"] == "S14_OWCSMP_Crown":
            add(row, 73, "定向掉落 · 母牛之王", "Target farm · The Cow King")
        elif row.get("isMythic"):
            add(row, 73, "世界掉落 · 可挑战巢穴首领", "World drop · Also from Lair Bosses")
        # Absence of a drop table is not evidence of a world drop.
    for row in catalog["aspect"]:
        # Old TR_ASP_* dungeon records still exist but are not active first-clear rewards.
        check(row["source"] == "Legendary", row["key"])
        add(row, 104, "世界掉落 · 分解对应传奇装备",
            "World drop · Salvage a Legendary with this Aspect")
    result = [{"zhCN": zh, "enUS": en, group: dict(sorted(keys.items()))}
              for (group, zh, en), keys in sorted(groups.items())]
    return {"build": BUILD, "sources": result}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client", type=Path, required=True)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    value = generate(args.client)
    encoded = (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode()
    if args.write:
        OUTPUT.write_bytes(encoded)
    check(OUTPUT.is_file() and OUTPUT.read_bytes() == encoded, "Stale equipment-sources.json")
    print({key: sum(len(row.get(key, {})) for row in value["sources"]) for key in ("Item", "Affix")})
