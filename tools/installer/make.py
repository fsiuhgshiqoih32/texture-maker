"""Makes the installer from a finished zip, so that both hold the same files.
Usage: python tools/installer/make.py [ZIP]     default: the version in Cargo.toml, from dist/
It needs NSIS 3 (https://nsis.sourceforge.io): on the PATH, where its own installer puts it, or in the folder NSIS_HOME."""
import os, re, shutil, subprocess, sys, tempfile, zipfile
here = os.path.dirname(os.path.abspath(__file__))
root = os.path.dirname(os.path.dirname(here))

def nsis():
    places = [os.environ.get("NSIS_HOME"), *(os.path.join(os.environ.get(v, ""), "NSIS") for v in ("ProgramFiles(x86)", "ProgramFiles")), os.path.join(os.environ.get("LOCALAPPDATA", ""), "tauri", "NSIS")]
    found = shutil.which("makensis") or next((f"{p}/makensis.exe" for p in places if p and os.path.isfile(f"{p}/makensis.exe")), None)
    if not found: sys.exit("The installer needs NSIS 3 from https://nsis.sourceforge.io. If it is in an unusual folder, set NSIS_HOME to that folder.")
    return found

def make(zip_path):
    version = re.search(r"texture-maker-(\d+\.\d+\.\d+)-windows\.zip$", zip_path)[1]
    out = os.path.join(os.path.dirname(os.path.abspath(zip_path)), f"texture-maker-{version}-setup.exe")
    with tempfile.TemporaryDirectory() as t:
        with zipfile.ZipFile(zip_path) as z: z.extractall(t)
        files = os.path.join(t, f"Texture Maker {version}")
        # The uninstaller removes files by name. One that it does not know would stay behind.
        script = open(f"{here}/setup.nsi", encoding="utf8").read()
        for f in os.listdir(files):
            if f != "docs" and f'$INSTDIR\\{f}"' not in script and f'Gone "{f.replace("Texture Maker", "${APP}")}"' not in script: sys.exit(f"setup.nsi does not remove {f} yet")
        for f in os.listdir(f"{files}/docs"):
            if not f.endswith((".png", ".jpg")): sys.exit(f"setup.nsi does not remove docs/{f} yet")
        subprocess.run([nsis(), "/V2", "/WX", "/INPUTCHARSET", "UTF8", f"/DVERSION={version}", f"/DFILES={files}", f"/DOUT={out}", f"{here}/setup.nsi"], check=True, creationflags=getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0))
    print(f"{out}  {os.path.getsize(out) / 1e6:.1f} MB")
    return out

if __name__ == "__main__":
    version = re.search(r'^version = "(.+?)"', open(f"{root}/Cargo.toml", encoding="utf8").read(), re.M)[1]
    make(sys.argv[1] if len(sys.argv) > 1 else f"{root}/dist/texture-maker-{version}-windows.zip")
