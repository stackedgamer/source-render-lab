"""Names the game's functions in a perf profile by the profiling labels they use.

The game's libraries keep few symbols, but VPROF labels ("C_BaseAnimating::SetupBones")
stay in the code that uses them. A function is the call or vtable target at or before an
address; it gets the labels its code loads. perf must have recorded call stacks (-g).

Usage: perf_names.py <perf.data> <game folder> [--tid N] [--top N] [--tree lib+addr]
  ranks functions by time with their callees included, or prints the tree under one;
  also writes <perf.data>.folded (flame-graph stacks) and <perf.data>.names.
"""
import argparse, bisect, collections, re, subprocess

LIBS = ["cstrike/bin/linux64/client.so", "bin/linux64/engine.so", "bin/linux64/materialsystem.so",
        "bin/linux64/shaderapivk.so", "bin/linux64/studiorender.so", "bin/linux64/libdxvk_d3d9.so",
        "bin/linux64/datacache.so", "bin/linux64/vphysics.so"]
LABEL = re.compile(r"^[A-Za-z_]\w*(::[A-Za-z_~]\w*)+( [\w ]+)?$|^[A-Z]\w+[A-Z]\w+$")


def run(*a):
    return subprocess.run(a, capture_output=True, text=True, errors="replace").stdout


class Lib:
    def __init__(self, path):
        raw = open(path, "rb").read()
        secs = [(int(va, 16), int(off, 16), int(size, 16)) for va, off, size in
                re.findall(r"\]\s+\S+\s+\S+\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)", run("readelf", "-SW", path))]
        self.load = [(int(m[2], 16), int(m[1], 16), int(m[3], 16)) for m in
                     re.finditer(r"LOAD\s+0x([0-9a-f]+)\s+0x([0-9a-f]+)\s+0x[0-9a-f]+\s+0x([0-9a-f]+)\s+0x[0-9a-f]+\s+R\s*E",
                                 run("readelf", "-lW", path))]

        def string_at(va):
            for a, off, size in secs:
                if a and a <= va < a + size:
                    o = off + va - a
                    e = raw.find(b"\0", o, o + 300)
                    try:
                        s = raw[o:e].decode() if e > o else ""
                    except UnicodeDecodeError:
                        return None
                    return s if len(s) >= 4 and s.isprintable() else None

        starts, refs, self.exports = set(), [], {}
        for line in run("nm", "-D", "--defined-only", "-C", path).splitlines():
            p = line.split(None, 2)
            if len(p) == 3 and p[1] in "tTwW":
                starts.add(int(p[0], 16))
                self.exports[int(p[0], 16)] = p[2]
        for line in run("readelf", "-rW", path).splitlines():
            p = line.split()
            if len(p) >= 4 and p[2] == "R_X86_64_RELATIVE":
                starts.add(int(p[3], 16))  # vtable entries, among others
        call = re.compile(r"^\s*([0-9a-f]+):\s+call\s+([0-9a-f]+) ")
        lea = re.compile(r"^\s*([0-9a-f]+):\s+lea\s+.*#\s*([0-9a-f]+)")
        for line in run("objdump", "-d", "--no-show-raw-insn", path).splitlines():
            if m := call.match(line):
                starts.add(int(m[2], 16))
            elif (m := lea.match(line)) and (s := string_at(int(m[2], 16))) and LABEL.match(s):
                refs.append((int(m[1], 16), s))
        self.starts = sorted(starts)
        self.labels = collections.defaultdict(list)
        for at, s in refs:
            if s not in self.labels[self.func(at)]:
                self.labels[self.func(at)].append(s)

    def func(self, va):
        i = bisect.bisect_right(self.starts, va) - 1
        return self.starts[i] if i >= 0 else 0

    def label(self, f):
        if f in self.exports:
            return self.exports[f][:70]
        return " | ".join(self.labels[f][:3])[:110] if f in self.labels else "?"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("data"), ap.add_argument("game")
    ap.add_argument("--tid"), ap.add_argument("--top", type=int, default=60), ap.add_argument("--tree")
    a = ap.parse_args()
    paths = {p.rsplit("/", 1)[-1]: f"{a.game}/{p}" for p in LIBS}
    maps, libs = [], {}
    for line in run("perf", "script", "-i", a.data, "--show-mmap-events").splitlines():
        if (m := re.search(r"\[0x([0-9a-f]+)\(0x([0-9a-f]+)\) @ 0x([0-9a-f]+) .*\]: r-xp (.*)$", line)):
            name = m[4].rsplit("/", 1)[-1]
            if name in paths:
                s = int(m[1], 16)
                maps.append((s, s + int(m[2], 16), int(m[3], 16), name))
                libs.setdefault(name, None)
    for name in libs:
        libs[name] = Lib(paths[name])

    def key(addr):
        for s, e, pg, name in maps:
            if s <= addr < e:
                off = addr - s + pg
                va = next((off - fo + v for v, fo, size in libs[name].load if fo <= off < fo + size), off)
                return f"{name.split('.')[0]}+{libs[name].func(va):x}", name
        return None, None

    incl, folded, names, total = collections.Counter(), collections.Counter(), {}, 0
    for block in run("perf", "script", "-i", a.data, "-F", "tid,ip,dso").split("\n\n"):
        lines = block.strip().splitlines()
        if not lines or (a.tid and lines[0].split()[0] != a.tid):
            continue
        total += 1
        stack = []
        for l in lines[1:]:
            k, name = key(int(l.split()[0], 16))
            if k:
                stack.append(k)
                names[k] = libs[name].label(int(k.split("+")[1], 16))
        for k in set(stack):
            incl[k] += 1
        folded[";".join(reversed(stack))] += 1
    with open(a.data + ".folded", "w") as f:
        f.writelines(f"{k} {n}\n" for k, n in folded.items())
    with open(a.data + ".names", "w") as f:
        f.writelines(f"{k}\t{v}\n" for k, v in names.items())
    if a.tree:
        show_tree(a.tree, folded, names, total)
        return
    print(f"{total} samples; % with callees included")
    for k, n in incl.most_common(a.top):
        print(f"{100 * n / total:5.1f}  {k:16} {names[k]}")


def show_tree(root, folded, names, total, minp=2.0):
    def walk(stacks, d):
        kids = collections.Counter()
        for fr, n in stacks:
            kids[fr[d] if len(fr) > d else "(self)"] += n
        for k, n in kids.most_common():
            if 100 * n / total < minp:
                break
            print(f"{100 * n / total:5.1f} {'  ' * d}{k} {names.get(k, '')[:70]}")
            if k != "(self)":
                walk([(fr, m) for fr, m in stacks if len(fr) > d and fr[d] == k], d + 1)
    walk([(s.split(";")[s.split(";").index(root):], n) for s, n in folded.items() if root in s.split(";")], 0)


main()
