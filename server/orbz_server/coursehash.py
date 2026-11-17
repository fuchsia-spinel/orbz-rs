"""The identity of a course: a SHA-256 over everything that decides how it plays.

Must stay byte-for-byte the same as `crates/orbz/src/coursehash.rs` (the game computes it, the server recomputes it when
an administrator imports a game folder). The hash covers

* the mission file (`fps/data/missions/x.mis`), by content, not by name,
* every file it names with `terrainFile`, `interiorFile` or `shapeName` (paths as written, `~/` meaning `fps/`, `./` the
  mission's own folder, lower-cased, de-duplicated and sorted),
* the mission's own script `x.cs` next to it, if there is one (fed last, after the sorted references).

A referenced file that does not exist contributes "missing", so a course whose files are not all installed gets a different
hash from the complete one and cannot post scores on its board.

    H = sha256( "orbz-course-v1\\0" || for each file in [mission content, refs sorted..., script]:
                u32le(len(path)) path  u64le(len(data))|0xFFFFFFFFFFFFFFFF  data )
"""
import hashlib
import os
import re
import struct

# ASCII-only on purpose: the game's implementation scans bytes, so `\s`, `\b` and case folding must not know about Latin-1
_REF = re.compile(r'(?i)\b(terrainFile|interiorFile|shapeName)\s*=\s*"([^"]*)"', re.ASCII)
_INFO = re.compile(r'new ScriptObject\(MissionInfo\) \{(.*?)\};', re.S)
_FIELD = re.compile(r'(?i)\b(\w+)\s*=\s*"((?:[^"\\]|\\.)*)"', re.ASCII)
_ESC = re.compile(r"\\([^A-Za-z0-9])")


def unescape(v):
    """The script's own quoting: a name saved as Frickin\\' Freezin\\' is Frickin' Freezin'. Repeated until nothing changes, so a
    doubled escape cannot leave a backslash behind."""
    for _ in range(4):
        w = _ESC.sub(r"\1", v)
        if w == v:
            break
        v = w
    return v


MISSING = 0xFFFFFFFFFFFFFFFF


def lower(s):
    return "".join(c.lower() if "A" <= c <= "Z" else c for c in s)


def norm(path, mission_dir):
    p = path.replace("\\", "/")
    if p.startswith("~/"):
        p = "fps/" + p[2:]
    elif p.startswith("./"):
        p = (mission_dir + "/" + p[2:]) if mission_dir else p[2:]
    return lower(p)


def refs_of(text, mission_rel):
    mission_dir = mission_rel.rsplit("/", 1)[0] if "/" in mission_rel else ""
    out = set()
    for _k, v in _REF.findall(text):
        if v.strip():
            out.add(norm(v.strip(), mission_dir))
    return sorted(out)


def script_of(mission_rel):
    stem = mission_rel.rsplit(".", 1)[0] if "." in mission_rel.rsplit("/", 1)[-1] else mission_rel
    return lower(stem) + ".cs"


class Tree:
    """Case-insensitive file lookup over one or more game folders (the first that has a file wins, like the engine)."""

    def __init__(self, roots):
        self.roots = [os.path.abspath(r) for r in roots]
        self._idx = {}
        for r in self.roots:
            for dp, _dn, fn in os.walk(r):
                for f in fn:
                    full = os.path.join(dp, f)
                    rel = os.path.relpath(full, r).replace(os.sep, "/").lower()
                    self._idx.setdefault(rel, full)

    def find(self, rel):
        return self._idx.get(rel.lower())

    def missions(self):
        return sorted(k for k in self._idx if k.startswith("fps/data/missions/") and k.endswith(".mis") and k.count("/") == 3)


def _feed(h, path, data):
    pb = path.encode("latin-1", "replace")
    h.update(struct.pack("<I", len(pb)))
    h.update(pb)
    if data is None:
        h.update(struct.pack("<Q", MISSING))
    else:
        h.update(struct.pack("<Q", len(data)))
        h.update(data)


def course_hash(tree, mission_rel):
    """-> (hex digest, [files], missing files) or None when the mission itself is not there."""
    mp = tree.find(mission_rel)
    if mp is None:
        return None
    with open(mp, "rb") as f:
        mission = f.read()
    refs = refs_of(mission.decode("latin-1"), lower(mission_rel))
    h = hashlib.sha256()
    h.update(b"orbz-course-v1\0")
    _feed(h, "mission", mission)
    # the mission's own script, if it has one, counts after the files it names
    sp = tree.find(script_of(mission_rel))
    missing = []
    for r in refs:
        p = tree.find(r)
        data = None
        if p is not None:
            with open(p, "rb") as f:
                data = f.read()
        else:
            missing.append(r)
        _feed(h, r, data)
    if sp is not None:
        with open(sp, "rb") as f:
            _feed(h, script_of(mission_rel), f.read())
        refs = refs + [script_of(mission_rel)]
    return h.hexdigest(), refs, missing


def course_info(tree, mission_rel):
    """Name / sort index / image from the mission's MissionInfo block, or None if it has none (not a course)."""
    mp = tree.find(mission_rel)
    if mp is None:
        return None
    with open(mp, "rb") as f:
        text = f.read().decode("latin-1")
    m = _INFO.search(text)
    if not m:
        return None
    fields = {k.lower(): v for k, v in _FIELD.findall(m.group(1))}
    if "sortindex" not in fields:
        return None
    return {"name": unescape(fields.get("name", "")), "sort": fields["sortindex"], "image": fields.get("image", "")}


def _group(text, name):
    """The body of `new SimGroup(name) { ... }` (brace matched), or ''."""
    m = re.search(r'(?i)new\s+SimGroup\(\s*%s\s*\)\s*\{' % re.escape(name), text)
    if not m:
        return ""
    i, depth = m.end(), 1
    while depth and i < len(text):
        c = text[i]
        depth += (c == "{") - (c == "}")
        i += 1
    return text[m.end():i]


def course_targets(tree, mission_rel):
    """How many targets must be hit to finish the course (the `targets` group; bonus targets are not counted), or None."""
    mp = tree.find(mission_rel)
    if mp is None:
        return None
    with open(mp, "rb") as f:
        text = f.read().decode("latin-1")
    g = _group(text, "targets")
    return len(re.findall(r'(?i)\btargetPoints\s*=', g)) if g else None
