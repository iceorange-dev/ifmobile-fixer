# Third-party code

This project is MIT licensed. The notices below and those of all Rust crates are in `licenses/` and in the app.

| Project | License | Use |
| --- | --- | --- |
| [CarrierSelector](https://github.com/carrierselector/CarrierSelector) | MIT | The SIM-scoped package and its removal, reimplemented; its firmware reader runs at build time |
| [CarrierSelector-iOS](https://github.com/dreamw0rk/CarrierSelector-iOS) | MIT | The on-device install flow, reimplemented |
| [AirCard-iOS](https://github.com/Mak5er/AirCard-iOS) | MIT | Origin of the on-device pairing |
| [idevice](https://github.com/jkcoxson/idevice) `7bd551c` | MIT | Device services; `rust-core/vendor/idevice` is AirCard's copy, which reads iOS 27's pairing answers and AFC `LinkTarget` |
| [boringtun](https://github.com/cloudflare/boringtun) | BSD-3-Clause | WireGuard protocol |
| [em_proxy](https://github.com/SideStore/em_proxy) | – | Only its published tunnel keys and addresses |

The carrier bundles belong to Apple and are not covered by the MIT license. They are not in this repository: `scripts/fetch_packages.py` reads them from Apple's firmware and checks Apple's signatures.
