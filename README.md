# jp-sim-voice-fixer

在 iPhone 上修復日本 docomo 網路（44010）的 SIM 在台灣漫遊時「有訊號、無法撥號」的問題。App 名稱是 **日卡漫遊修復**，全程在手機上完成，不需要電腦。

支援 **iPhone19,4／iOS 27.1–27.3**。個人專案，與電信業者無關；已測試 iPhone19,4／iOS 27.3.1 上的 ifmobile 與 [JB Mobile](https://jbmobile.jp/)，其他 docomo 系門號還沒測過；au 與 SoftBank 網路的 SIM 不適用。

## 使用

1. 從 [Releases](https://github.com/iceorange-dev/jp-sim-voice-fixer/releases/latest) 下載 IPA，用 LCSign 等工具簽名安裝。
2. 連上 Wi-Fi，照 App 的指示開啟 [WireGuard](https://apps.apple.com/app/id1441195209) 通道並配對，兩者都只需設定一次。
3. 在要修復的 SIM 卡片按「修復語音」。幾秒後生效，不用重新開機。
4. 照 App 的說明安裝漫遊語音描述檔。

要復原時按「還原並重新開機」，再到「設定 → 一般 → VPN 與裝置管理」移除描述檔。更新 iOS 後若顯示「需要更新」，再按一次「修復語音」。赴日使用行動數據前請先還原。

- iOS 一次只能開一個 VPN，操作時要關閉其他 VPN。已有 SideStore 的 WireGuard 通道可以直接使用。
- App 只看 SIM 的網路和電信包，不會檢查能不能撥號；本來就能通話的 SIM 不要修復。
- WireGuard 通道的名稱仍是 `ifmobile`，已加入的不用重新加入。
- 1.0.x 的修復要用 1.0.x 在 iOS 27.1 還原。

## 原理

iOS 可以替單一 SIM 指定電信包。App 把 Apple 簽章的 `KDDI_BIGLOBE_LTE_only_jp` 原封不動裝給要修復的那張 SIM，版本與該版 iOS 內建的相同。還原時送出 `SupportedSIMs` 為空的 `Docomo_jp`，iOS 會移除已指定的電信包並拒收這一包。

手機不接受 App 直接連線到本機服務，所以借用 WireGuard 繞一圈：送往 `10.7.0.1` 的封包交給 App，App 對調位址後送回，資料不會離開手機。

## 建置

需要 Xcode 27.3、Rust、[uv](https://docs.astral.sh/uv/) 與 [XcodeGen](https://github.com/yonaskolb/XcodeGen)。

```sh
rustup target add aarch64-apple-ios
./scripts/build.sh
```

會先跑 lint 與測試，IPA 放在 `dist/`。第一次會從 Apple 的韌體取出電信包（幾 MB）；要支援新的 iOS，只需在 `scripts/fetch_packages.py` 加一行。

程式以 MIT 授權；使用的第三方專案見 [THIRD_PARTY.md](THIRD_PARTY.md)。
