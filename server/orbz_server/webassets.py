"""Artwork and game catalogue for the website, taken from an Orbz installation you own.

The game's pictures are the property of the game's makers and their licence does not let us pass them on, so they are not
part of this package. `python -m orbz_server web-assets <game folder>` copies the handful the site uses (logo, backdrop,
medal stars, menu buttons, one picture per course) out of *your* copy of the game into the site folder (`web_dir`) and writes
`catalog.json` next to them: for every Solo challenge its course and bronze / silver / gold scores, and every course's name and
picture. Without that folder the site still works, with plain text instead of pictures and "Challenge #n" for names.

Everything the site serves from `web_dir` is on the fixed list below: nothing else in the folder is ever reachable.
"""
import json
import os
import re
import shutil

from . import coursehash as CH

UI = "fps/client/ui/orbz/"

# published name -> path inside the game folder
FIXED = {
    "logo.png": UI + "logo.png",
    "background.jpg": UI + "background.jpg",
    "gold.png": UI + "icons/goldMedalBig.png",
    "silver.png": UI + "icons/silverMedalBig.png",
    "bronze.png": UI + "icons/bronzeMedalBig.png",
    "gold-small.png": UI + "icons/goldMedal.png",
    "silver-small.png": UI + "icons/silverMedal.png",
    "bronze-small.png": UI + "icons/bronzMedal.png",
    "btn-solo.png": UI + "buttons/solo.png",
    "btn-ranks.png": UI + "buttons/ranks.png",
    "btn-online.png": UI + "buttons/online.png",
}
THUMB = (320, 240)          # course pictures are 1024x768 JPEGs: shrunk when Pillow is there
_SAFE = re.compile(r"^[a-z0-9][a-z0-9_.-]{0,60}\.(png|jpg)\Z")


def asset_names(catalog=None):
    """Every file name the site may serve from <web_dir>/img."""
    names = set(FIXED)
    for c in (catalog or {}).get("courses", {}).values():
        if c.get("image"):
            names.add(c["image"])
    return {n for n in names if _SAFE.match(n)}


# ------------------------------------------------------------------------------ catalogue
_SET = re.compile(r"^\s*\$Challenge::(\w+)\[%i\]\s*=\s*(.*?);\s*$")
_IDX = re.compile(r"^\s*%i\s*=\s*(\d+)\s*;")
_STR = re.compile(r'^"(.*)"$')


def parse_solo(text):
    """The challenge table of `solo.cs`: a list of dicts (course sort index, medals, time limit, tip)."""
    out, i = [], -1
    for line in text.splitlines():
        m = _IDX.match(line)
        if m:
            i = int(m.group(1))
            continue
        if line.strip() == "%i++;":
            i += 1
            continue
        m = _SET.match(line)
        if not m or i < 0:
            continue
        while len(out) <= i:
            out.append({})
        v = m.group(2).strip()
        s = _STR.match(v)
        out[i][m.group(1)] = s.group(1) if s else v
    res = []
    for c in out:
        def num(k):
            v = c.get(k, "0")
            return int(v) if re.fullmatch(r"-?\d+", v) else 0
        res.append({"course": num("course"), "bronze": num("bronzeMedal"), "silver": num("silverMedal"),
                    "gold": num("goldMedal"), "minutes": num("timeLimit"), "rounds": num("rounds"),
                    "bots": num("bots"), "tip": c.get("tip", "")[:200]})
    return res


def _image_name(path):
    base = os.path.basename(path.replace("\\", "/")).lower()
    return base if _SAFE.match(base) else ""


def script_roots():
    """Where the Rust port keeps the game's script sources (the original ships `solo.cs` only compiled, as `.dso`)."""
    here = os.path.dirname(os.path.abspath(__file__))
    base = os.path.normpath(os.path.join(here, "..", "..", "crates", "orbz", "scripts", "base"))
    return [base] if os.path.isdir(base) else []


def build_catalog(roots):
    tree = CH.Tree(list(roots) + script_roots())
    solo = tree.find("fps/client/scripts/solo.cs")
    challenges = []
    if solo:
        with open(solo, "rb") as f:
            challenges = parse_solo(f.read().decode("latin-1"))
    courses = {}
    for m in tree.missions():
        info = CH.course_info(tree, m)
        if info is None or not info["sort"].lstrip("-").isdigit():
            continue
        courses[info["sort"]] = {"name": info["name"][:48], "image": _image_name(info["image"]),
                                 "source": _find(tree, info["image"])}
    return challenges, courses


def _find(tree, rel):
    return tree.find(rel.replace("\\", "/")) if rel else None


def build(roots, out_dir):
    """-> (files written, challenges, courses, notes)"""
    tree = CH.Tree(roots)
    challenges, courses = build_catalog(roots)
    if not challenges:
        notes = ["no solo.cs source found (the original game ships it compiled): the challenge list will be empty; "
                 "pass --extra <folder with fps/client/scripts/solo.cs>"]
    else:
        notes = []
    img = os.path.join(out_dir, "img")
    os.makedirs(img, exist_ok=True)
    n = 0
    try:
        from PIL import Image
    except ImportError:
        Image = None
        notes.append("Pillow is not installed: course pictures are copied at full size (1024x768)")
    for name, rel in FIXED.items():
        src = tree.find(rel)
        if src is None:
            notes.append("missing in the game folder: " + rel)
            continue
        shutil.copyfile(src, os.path.join(img, name))
        n += 1
    cat_courses = {}
    for sort, c in courses.items():
        entry = {"name": c["name"], "image": ""}
        if c["image"] and c["source"]:
            dst = os.path.join(img, c["image"])
            if Image is not None:
                try:
                    im = Image.open(c["source"]).convert("RGB")
                    im.thumbnail(THUMB)
                    im.save(dst, "JPEG", quality=82, optimize=True)
                except Exception as exc:                      # an unreadable picture: no picture, not a failed run
                    notes.append("%s: %s" % (c["image"], exc))
                    cat_courses[sort] = entry
                    continue
            else:
                shutil.copyfile(c["source"], dst)
            entry["image"] = c["image"]
            n += 1
        cat_courses[sort] = entry
    cat = {"version": 1, "challenges": challenges, "courses": cat_courses}
    tmp = os.path.join(out_dir, "catalog.json.tmp")
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(cat, f, indent=1, sort_keys=True)
    os.replace(tmp, os.path.join(out_dir, "catalog.json"))
    return n, len(challenges), len(cat_courses), notes


def load_catalog(web_dir):
    """The catalogue written by `build`, validated; an empty one when it is missing or damaged."""
    empty = {"challenges": [], "courses": {}}
    if not web_dir:
        return empty
    try:
        with open(os.path.join(web_dir, "catalog.json"), "r", encoding="utf-8") as f:
            raw = json.load(f)
    except (OSError, ValueError):
        return empty
    if not isinstance(raw, dict):
        return empty
    ints = ("course", "bronze", "silver", "gold", "minutes", "rounds", "bots")
    chal = []
    for c in raw.get("challenges", [])[:1000]:
        if isinstance(c, dict):
            d = {k: (c.get(k) if isinstance(c.get(k), int) and not isinstance(c.get(k), bool) else 0) for k in ints}
            d["tip"] = c.get("tip") if isinstance(c.get("tip"), str) else ""
            chal.append(d)
    courses = {}
    for k, v in (raw.get("courses") or {}).items():
        if isinstance(k, str) and re.fullmatch(r"-?\d{1,6}", k) and isinstance(v, dict):
            img = v.get("image") if isinstance(v.get("image"), str) else ""
            # a catalogue made by an older version kept the script's quoting (Winter\'s Crown)
            courses[k] = {"name": CH.unescape(str(v.get("name", "")))[:48], "image": img if _SAFE.match(img) else ""}
    return {"challenges": chal, "courses": courses}
