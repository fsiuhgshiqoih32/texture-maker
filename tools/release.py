"""Publishes a new version. Everyone who has 1.4.0 or newer is told about it the next time the window opens.

  python tools/release.py            check everything, build it, and show what would be published
  python tools/release.py --publish  the same, then put it on GitHub

Before that: raise the version in Cargo.toml, write what is new in CHANGES.md, run the tests, commit."""
import hashlib, json, os, re, subprocess, sys, tempfile, time, urllib.request, zipfile

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = "fsiuhgshiqoih32/texture-maker"
publish = "--publish" in sys.argv[1:]
places = [a for a in sys.argv[1:] if not a.startswith("--")]

def run(*args, check=True):
    r = subprocess.run(args, cwd=root, capture_output=True, text=True, encoding="utf8")
    if check and r.returncode: sys.exit(f"{' '.join(args[:3])} failed:\n{r.stderr or r.stdout}")
    return r.stdout.strip()

def number(v): return tuple(int(x) for x in v.split("."))

def stop_if(wrong, why):
    if wrong: sys.exit(f"Not published: {why}")

version = re.search(r'^version = "(\d+\.\d+\.\d+)"', open(f"{root}/Cargo.toml", encoding="utf8").read(), re.M)[1]
live = json.loads(run("gh", "release", "view", "--repo", REPO, "--json", "tagName"))["tagName"].lstrip("v")
stop_if(number(version) <= number(live), f"version {live} is already out. Raise the version in Cargo.toml, it says {version}")
lock = re.search(r'name = "texture-maker"\r?\nversion = "(.+?)"', open(f"{root}/Cargo.lock", encoding="utf8").read())[1]
stop_if(lock != version, f"Cargo.lock still says {lock}. Build once, then commit it")
news = re.search(rf"^## {re.escape(version)}\s*\n(.*?)(?=^## |\Z)", open(f"{root}/CHANGES.md", encoding="utf8").read(), re.M | re.S)
stop_if(not news or not news[1].strip(), f"CHANGES.md has nothing about {version}")
stop_if(run("git", "status", "--porcelain"), "some changes are not committed yet")
stop_if(run("git", "branch", "--show-current") != "main", "this is not the branch main")
run("git", "fetch", "origin", "main")
stop_if(run("git", "rev-list", "HEAD..origin/main"), "GitHub has changes that are not here")

print(f"Building version {version} (the newest one out is {live}) ...", flush=True)
r = subprocess.run([sys.executable, f"{root}/tools/package.py", *places[:1]], cwd=root)
stop_if(r.returncode, "it could not be built")
files = [f"texture-maker-{version}-setup.exe", f"texture-maker-{version}-windows.zip", f"texture-maker-{version}.mcpb"]
sums = "".join(f"{hashlib.sha256(open(f'{root}/dist/{f}', 'rb').read()).hexdigest()}  {f}\n" for f in files)
# Every copy that is out there reads this file to learn about new versions, so its form must stay.
open(f"{root}/dist/SHA256SUMS.txt", "w", encoding="ascii", newline="\n").write(sums)

# The zip must be what an older version can put in its place.
with tempfile.TemporaryDirectory() as t, zipfile.ZipFile(f"{root}/dist/{files[1]}") as z:
    names = z.namelist()
    stop_if({n.split("/")[0] for n in names} != {f"Texture Maker {version}"}, "the zip has more than one folder")
    for p in ("Texture Maker.exe", "texmaker.exe"): stop_if(f"Texture Maker {version}/{p}" not in names, f"{p} is missing in the zip")
    z.extractall(t)
    said = subprocess.run([f"{t}/Texture Maker {version}/texmaker.exe", "--version"], capture_output=True, text=True).stdout
    stop_if(version not in said, f"the program in the zip says {said!r}")

notes = f"""{news[1].strip()}

---

**New here?** Download `{files[0]}` and open it. It runs on Windows 10 and 11 and needs no administrator. Windows may warn you, because the program is not signed: press **More info**, then **Run anyway**.

Without installing: unpack `{files[1]}` and open `Texture Maker.exe`. For Claude Desktop, open `{files[2]}`. `SHA256SUMS.txt` has the checksums of the files.
"""
open(f"{root}/dist/notes.md", "w", encoding="utf8", newline="\n").write(notes)
print(f"\n{notes}\n{sums}")
if not publish:
    print("Everything is ready. Nothing was published; add --publish for that.")
    sys.exit()

run("git", "push", "origin", "main")
run("gh", "release", "create", f"v{version}", *[f"dist/{f}" for f in files], "dist/SHA256SUMS.txt", "--repo", REPO, "--target", run("git", "rev-parse", "HEAD"), "--title", f"Texture Maker {version}", "--notes-file", "dist/notes.md", "--latest")
for _ in range(10): # what the older versions see
    seen = urllib.request.urlopen(f"https://github.com/{REPO}/releases/latest/download/SHA256SUMS.txt", timeout=30).read().decode()
    if seen == sums: break
    time.sleep(3)
else: sys.exit("It is published, but the newest version that GitHub names is still another one. Look at the releases page.")
print(f"Version {version} is out: https://github.com/{REPO}/releases/tag/v{version}")
