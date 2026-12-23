"""Writes THIRD-PARTY-LICENSES.txt: every library inside the programs, with its licence text."""
import glob, os, re, subprocess, sys
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
tree = subprocess.run(["cargo", "tree", "--offline", "-e", "normal", "--target", "x86_64-pc-windows-msvc", "--prefix", "none", "--format", "{p}|{l}"], cwd=root, capture_output=True, text=True, check=True).stdout
crates = sorted({l.replace(" (*)", "") for l in tree.splitlines() if l and not l.startswith("texture-maker ")})
home = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
texts, lines, missing = {}, [], []
for c in crates:
    (name, version), lic = c.split("|")[0].split()[:2], c.split("|")[1]
    folder = glob.glob(f"{home}/registry/src/*/{name}-{version[1:]}")[0]
    files = [f for f in glob.glob(folder + "/**/*", recursive=True) if os.path.isfile(f) and "/target/" not in f and re.search(r"(licen[sc]e|copying|notice|ofl|ufl)", os.path.basename(f), re.I) and not f.endswith((".rs", ".toml", ".json", ".py", ".sh"))]
    lines.append(f"{name} {version[1:]}: {lic}")
    if not files: missing.append(f"{name} ({lic})")
    for f in files:
        t = open(f, encoding="utf8", errors="replace").read().strip()
        texts.setdefault(re.sub(r"\s+", " ", t), [t, []])[1].append(f"{name} {version[1:]}")
out = "Texture Maker is built with these libraries and fonts. Thank you to their makers.\n\n" + "\n".join(lines) + "\n"
if missing: out += "\nThese come without a licence file of their own; the licence named above applies, see the same text below:\n" + "\n".join(missing) + "\n"
for t, who in texts.values(): out += "\n" + "=" * 78 + "\n" + ", ".join(dict.fromkeys(who)) + "\n" + "-" * 78 + "\n" + t + "\n"
open(root + "/THIRD-PARTY-LICENSES.txt", "w", encoding="utf8", newline="\n").write(out)
print(len(crates), "libraries,", len(texts), "texts,", len(missing), "without a file:", ", ".join(missing))
