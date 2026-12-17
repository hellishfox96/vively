"""Build the public release from an explicit list. Never include a local profile."""
import re
import shutil
import sys
import tarfile
import zipfile
from pathlib import Path

platform, binary, tag = sys.argv[1:]
version = re.search(r'^version = "(\d+\.\d+\.\d+)"$', Path("Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
if tag != f"v{version}" or platform not in ("windows", "linux"):
    raise SystemExit(f"Expected v{version} and windows/linux")
output = Path("release")
output.mkdir(exist_ok=True)
windows = platform == "windows"
exe = "Vively.exe" if windows else "Vively"
suffix = "windows-x64" if windows else "linux-x86_64"
shutil.copyfile(binary, output / ("Vively-" + suffix + (".exe" if windows else "")))
for portable in (False, True):
    files = {exe: binary, "HeadAudio-LICENSE.txt": "third_party/HeadAudio/LICENSE"}
    if portable:
        files["portable.txt"] = "portable.txt"
    if not windows:
        files["LINUX.md"] = "LINUX.md"
    folder = "Vively-Portable" if portable else "Vively"
    name = f"{folder}-{version}-{suffix}"
    if windows:
        with zipfile.ZipFile(output / (name + ".zip"), "w", zipfile.ZIP_DEFLATED) as archive:
            for dest, source in files.items():
                archive.write(source, f"{folder}/{dest}")
    else:
        with tarfile.open(output / (name + ".tar.gz"), "w:gz") as archive:
            for dest, source in files.items():
                entry = archive.gettarinfo(source, f"{folder}/{dest}")
                entry.mode = 0o755 if dest == exe else 0o644
                with open(source, "rb") as stream:
                    archive.addfile(entry, stream)
