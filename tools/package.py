"""Builds a release and packs it in dist/: the installer, the zip and the .mcpb file for Claude Desktop.
Usage: python tools/package.py [FOLDER_FOR_BUILDING]"""
import json, os, re, subprocess, sys, zipfile
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, f"{root}/tools/installer")
import make
make.nsis() # better to miss it now than after building
target = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else f"{root}/target")
built = f"{target}/release"
# Without this, the names of folders on the builder's computer would end up inside the programs.
cargo_home = os.path.abspath(os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo")))
flags = ["-C", "target-feature=+crt-static", f"--remap-path-prefix={cargo_home}=cargo", f"--remap-path-prefix={target}=build", f"--remap-path-prefix={root}=texture-maker"]
env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags), "CARGO_TARGET_DIR": target}
subprocess.run(["cargo", "build", "--release", "--bins", "-j", str(max(1, os.cpu_count() // 3))], cwd=root, env=env, check=True, creationflags=getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0))
for f in ("texmaker.exe", "texture-maker.exe"):
    inside = open(f"{built}/{f}", "rb").read().lower()
    for private in (os.path.expanduser("~"), root):
        for form in (private, private.replace("\\", "/"), private.replace("\\", "\\\\")):
            for code in ("utf8", "utf-16-le"):
                if form.lower().encode(code) in inside: sys.exit(f"{f} contains the folder name {form}")
version = re.search(r'^version = "(.+?)"', open(f"{root}/Cargo.toml", encoding="utf8").read(), re.M)[1]
dist = f"{root}/dist"
os.makedirs(dist, exist_ok=True)

def pack(name, files):
    path = f"{dist}/{name}"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for inside, source in files:
            if isinstance(source, bytes): z.writestr(inside, source)
            else: z.write(source, inside)
    print(f"{path}  {os.path.getsize(path) / 1e6:.1f} MB")

papers = [(f, f"{root}/{f}") for f in ("README.md", "LICENSE", "CHANGES.md", "THIRD-PARTY-LICENSES.txt")]
ask = "\n".join(['{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"package","version":"1"}}}', '{"jsonrpc":"2.0","id":2,"method":"tools/list"}']) + "\n"
answer = subprocess.run([f"{built}/texmaker.exe", "serve"], input=ask, capture_output=True, text=True, encoding="utf8", check=True).stdout.splitlines()
tools = [{"name": t["name"], "description": t["description"]} for t in json.loads(answer[1])["result"]["tools"]]
manifest = {
    "manifest_version": "0.4", "name": "texture-maker", "display_name": "Texture Maker", "version": version,
    "description": "Makes seamless game textures: Claude picks or writes a material, looks at the result, and saves all maps.",
    "long_description": "1491 ready-made textures from 199 materials, a language for new ones, photo matching, and files for Blender, Roblox, Unity, Unreal and Godot. Works offline.",
    "author": {"name": "Texture Maker"}, "license": "MIT", "icon": "icon.png", "keywords": ["textures", "materials", "pbr", "games", "blender", "roblox"],
    "server": {"type": "binary", "entry_point": "server/texmaker.exe", "mcp_config": {"command": "${__dirname}/server/texmaker.exe", "args": ["serve"], "env": {}}},
    "tools": tools, "compatibility": {"platforms": ["win32"]},
}
folder = f"Texture Maker {version}/"
mcpb = f"texture-maker-{version}.mcpb"
pack(mcpb, [("manifest.json", json.dumps(manifest, indent=2).encode()), ("icon.png", f"{root}/assets/icon.png"), ("server/texmaker.exe", f"{built}/texmaker.exe")] + [papers[1], papers[3]])
pack(f"texture-maker-{version}-windows.zip", [(folder + "Texture Maker.exe", f"{built}/texture-maker.exe"), (folder + "texmaker.exe", f"{built}/texmaker.exe"), (folder + "texture-maker.mcpb", f"{dist}/{mcpb}")]
     + [(folder + n, s) for n, s in papers] + [(f"{folder}docs/{f}", f"{root}/docs/{f}") for f in sorted(os.listdir(f"{root}/docs"))])
make.make(f"{dist}/texture-maker-{version}-windows.zip")
