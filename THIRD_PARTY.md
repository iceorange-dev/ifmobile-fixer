# Third-party code and resources

The project's own code is MIT licensed. Third-party code retains its original license; see `licenses/` and `licenses/Rust-dependencies.txt`. These notices are also bundled in the app.

| Component | Source | License / use |
| --- | --- | --- |
| CarrierSelector | [carrierselector/CarrierSelector](https://github.com/carrierselector/CarrierSelector), read at commit `f1a4378`; `tools/build_selector_ipcc.py` | MIT; SIM-scoped carrier package and the removal request |
| CarrierSelector-iOS | [dreamw0rk/CarrierSelector-iOS](https://github.com/dreamw0rk/CarrierSelector-iOS), read at commit `020b5ec`; `App/DeviceTransport.swift`, `Core/StockProfile.swift` | MIT; on-device upload and install flow |
| AirCard-iOS | [Mak5er/AirCard-iOS](https://github.com/Mak5er/AirCard-iOS), base commit `40640c4d827aeab8d798285b57d24fcf6be070d0` | MIT; pairing UI and Rust tunnel |
| idevice / idevice-ffi | [jkcoxson/idevice](https://github.com/jkcoxson/idevice/tree/7bd551c16c6dd2e058740d85a2d9399a51a776e9) | MIT; device service and pairing protocols |

`rust-core/vendor/idevice` and `idevice-ffi` preserve the AirCard dependency snapshot, including its OPACK back-reference and on-device pairing adaptations. The AFC parser also accepts `LinkTarget` alongside `st_link_target`, as required by the target iOS build. The dependency versions are fixed by `Cargo.lock`.

The ifmobile-specific UI, profile download server, SIM selection, local receipts and dedicated worker stack are maintained in this project. The carrier mechanism is reimplemented in Rust from the two CarrierSelector projects; none of their code is included. No developer device or SIM identifiers are embedded in the source or IPA.

The Apple carrier bundles the app sends (`KDDI_BIGLOBE_LTE_only_jp` and `Docomo_jp`, versions 72.0 and 73.0 for the iPhone19,4 hardware family) are not stored in this repository. `scripts/fetch_bundles.py` takes them unchanged from CarrierSelector's `catalog-ios27.2.1` release and packs them into the IPA; the SHA-256 of that archive is pinned in `rust-core/bundles.sha256` and checked by the app before every use. Apple files are **not covered by this project's MIT license** and remain the property of their respective rights holders.

The mobileconfig's internal `com.iceorange.ifmobile.test-i` identifier is retained for replacement compatibility with earlier personal builds. Its displayed name is **ifmobile 漫遊語音設定**.
