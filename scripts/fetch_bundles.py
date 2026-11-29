#!/usr/bin/env python3
"""Collect the Apple carrier bundles the app sends into Resources/carrier-bundles.zip.

The bundles are taken unchanged from CarrierSelector's catalog of Apple firmware
files; they are not kept in this repository. The result must match
rust-core/bundles.sha256, which the app checks again before every use.
"""
import hashlib
from pathlib import Path
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
URL = ("https://github.com/carrierselector/CarrierSelector/releases/download/"
       "catalog-ios27.2.1/embedded_catalog-ios27.2.1.zip")
CATALOG_SHA256 = "f6dbfd8bb075f210ee25b9c38b46cb1f57ea4f5c3cb46f99a796054c7f4e4fad"
# First iOS release of each firmware set -> its catalog folder for the iPhone19,4 hardware family.
SETS = {"27.0": "full-v63", "27.2": "ios2721-v63"}
BUNDLES = ("KDDI_BIGLOBE_LTE_only_jp", "Docomo_jp")


def sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


catalog = ROOT / "build" / "embedded_catalog-ios27.2.1.zip"
if not (catalog.exists() and sha256(catalog) == CATALOG_SHA256):
    catalog.parent.mkdir(exist_ok=True)
    print("Downloading the carrier catalog (172 MB)...")
    urllib.request.urlretrieve(URL, catalog)
    assert sha256(catalog) == CATALOG_SHA256, "Carrier catalog checksum mismatch"

output = ROOT / "Resources" / "carrier-bundles.zip"
with zipfile.ZipFile(catalog) as source, zipfile.ZipFile(output, "w") as target:
    names = source.namelist()
    for ios, folder in SETS.items():
        for bundle in BUNDLES:
            prefix = f"embedded_catalog/{folder}/{bundle}.bundle/"
            files = sorted(n for n in names if n.startswith(prefix) and not n.endswith("/"))
            assert files, f"Missing in catalog: {prefix}"
            for name in files:
                # Fixed metadata and no compression keep the archive byte-for-byte reproducible.
                entry = zipfile.ZipInfo(f"{ios}/{bundle}.bundle/{name[len(prefix):]}", (1980, 1, 1, 0, 0, 0))
                entry.compress_type = zipfile.ZIP_STORED
                entry.create_system = 3
                entry.external_attr = 0o100644 << 16
                target.writestr(entry, source.read(name))

expected = (ROOT / "rust-core" / "bundles.sha256").read_text().strip()
assert sha256(output) == expected, f"{output.name} is {sha256(output)}, expected {expected}"
print(f"Prepared {output.name} ({output.stat().st_size:,} bytes)")
