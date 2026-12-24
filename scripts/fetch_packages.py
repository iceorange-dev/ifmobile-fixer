#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["cryptography==51.0.1", "pyhpke==0.6.5", "libfsapfs-python==20261030"]
# ///
"""Make rust-core/carrier-packages.plist out of Apple's own iPhone firmware.

Only a few MB are downloaded and Apple's signature on each bundle is checked.
For a new iOS release, add it to FIRMWARE.
"""
import hashlib
import plistlib
import sys
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MODEL, BOARD = "iPhone19,4", "V68AP"
REPAIR, NATIVE = "KDDI_BIGLOBE_LTE_only_jp", "Docomo_jp"
# iOS release -> its latest version, build and folder on Apple's server.
FIRMWARE = {
    "27.1": ("27.1", "24A94425", "2026FallFCS/3f41a447-d8a6-48ae-83ae-056a64f57fd4"),
    "27.2": ("27.2.1", "24B91034", "2026FallFCS/a553d457-a2b6-4b9d-86f9-2f9d67631fd6"),
    "27.3": ("27.3.1", "24C101", "2026FallFCS/846e696e-ebd5-4bd7-8099-b33c9361b3a7"),
}
# CarrierSelector's firmware reader and signature check (MIT), imported from the archive.
READER = "CarrierSelector-7.1.1"
READER_URL = f"https://github.com/carrierselector/CarrierSelector/releases/download/v7.1.1/{READER}-source.zip"
READER_SHA256 = "b0574af59ca0529945e4568618d2e1819b42b13f27db1b3b5f03fa182dcae872"


def files_in(folder, prefix: str = "") -> dict[str, bytes]:
    found = {}
    for entry in folder.sub_file_entries:
        name = prefix + entry.get_name()
        nested = entry.get_number_of_sub_file_entries()
        found |= files_in(entry, f"{name}/") if nested else {name: entry.read_buffer(entry.get_size())}
    return found


def bundles(release: str) -> dict[str, dict[str, bytes]]:
    from carrier_cdn import ipsw
    from tools.build_selector_ipcc import verify_apple_signatures

    version, build, folder = FIRMWARE[release]
    url = f"https://updates.cdn-apple.com/{folder}/{MODEL}_{version}_{build}_Restore.ipsw"
    remote, manifest, info = ipsw._remote_and_manifest(url, MODEL, BOARD, build, version)
    _image, carriers = ipsw.AEAImage(remote, info, manifest).carrier_directory()
    wanted = {f"{name}.bundle": name for name in (REPAIR, NATIVE)}
    found = {wanted[e.get_name()]: files_in(e) for e in carriers.sub_file_entries if e.get_name() in wanted}
    for files in found.values():
        verify_apple_signatures(files)
    return found


def repair(files: dict[str, bytes]) -> dict:
    return {"version": plistlib.loads(files["Info.plist"])["CFBundleVersion"], "files": files}


def restore(files: dict[str, bytes]) -> dict[str, bytes]:
    carrier = plistlib.loads(files["carrier.plist"]) | {"SupportedSIMs": []}
    return files | {"carrier.plist": plistlib.dumps(carrier, fmt=plistlib.FMT_BINARY)}


archive = ROOT / "build" / f"{READER}.zip"
archive.parent.mkdir(exist_ok=True)
urllib.request.urlretrieve(READER_URL, archive)
assert hashlib.sha256(archive.read_bytes()).hexdigest() == READER_SHA256, "CarrierSelector has changed"
sys.path.insert(0, f"{archive}/{READER}/engine/core")
with ThreadPoolExecutor() as pool:
    firmware = dict(zip(FIRMWARE, pool.map(bundles, FIRMWARE)))
packages = {
    "repair": {f"{MODEL} {release}": repair(found[REPAIR]) for release, found in firmware.items()},
    "restore": restore(firmware[max(FIRMWARE)][NATIVE]),
}
(ROOT / "rust-core/carrier-packages.plist").write_bytes(plistlib.dumps(packages, fmt=plistlib.FMT_BINARY))
