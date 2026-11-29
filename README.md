# ifmobile-fixer

在 iPhone 上修復日本 ifmobile 門號於台灣漫遊時「有訊號、無法撥號」的問題。App 名稱為 **ifmobile Helper**，搭配 LocalDevVPN 使用，提供套用修復、安裝描述檔與還原功能。

## 支援版本

- **iPhone19,4／iOS 27**，「套用語音修復」限定此組合；iOS 27.2 以前使用 72.0 版電信包，27.2 起使用 73.0 版。
- 「還原原生設定」不限機型與版本。
- 日本 ifmobile（Docomo，MCC/MNC `44010`）＋台灣門號。

1.1.0 改用新的套用方式（見「原理與來源」）。套用已在 iPhone19,4／iOS 27.3 beta（24C5049f）實測：系統接受 73.0 版電信包（該版 iOS 內建為 74.0），用 App 的「重新開機」重開後，日本卡載入 `KDDI_BIGLOBE_LTE_only_jp` 並可撥通，台灣卡設定不變。**「還原原生設定」在新做法下尚未實測。**

更早的測試（雙卡、台灣卡行動上網／VoLTE／Wi-Fi 通話）是 1.0.x 在 iOS 27.1 上做的。只在我自己的這臺設備上測試過，僅供參考。這是個人專案，與電信業者無關。

## 使用

1. 從 [Releases](https://github.com/iceorange-dev/ifmobile-fixer/releases/latest) 下載 IPA，用 LCSign 或自己的簽名工具安裝；開啟並連線 [LocalDevVPN](https://apps.apple.com/app/id6755608044)。
2. App →「配對」→「建立配對」，到「設定 → 隱私權與安全性 → 開發者模式」完成配對，再回 App 按「重新讀取」。已有配對檔也可以直接匯入。
3. 按「套用語音修復」，等候完成。操作時保持 App 前景與 VPN 連線，先結束通話。送出後要重新開機才會生效：可以直接按 App 的「重新開機」，開機並連上 VPN 後，按「重新讀取」確認。
4. 先把行動數據選為日本卡，保持 Wi-Fi、關閉日本卡數據漫遊；按「安裝描述檔」，再到「設定 → 已下載描述檔」安裝 **ifmobile 漫遊語音設定**。完成後可把行動數據改回台灣卡。

還原時按「還原原生設定」，並在「設定 → 一般 → VPN 與裝置管理」移除語音描述檔；同樣要重新開機才會生效。即使 App 曾被刪除重裝，仍可用「還原原生設定」移除修復。

App 對每次套用只送出一次，不會自動重送。若送出後重新開機仍是原生設定，先按「還原原生設定」，再重新套用。

### 同時使用其他日本門號

- KDDI、SoftBank、樂天或外國漫遊型的上網 eSIM（例如 povo）不受影響，App 會標示為「日本門號」。
- 另一張門號若同樣是 Docomo 網路（`44010`），App 以先前的修復紀錄辨識 ifmobile；首次套用而無法分辨時，請先暫時關閉另一張。
- 還原時 ifmobile 線路必須開啟。

### 已知限制

- 1.0.x 套用的修復無法用 1.1.0 還原。請先用 1.0.x 在 iOS 27.1 還原，再更新 App 或 iOS。
- 依 CarrierSelector 的說明，套用的電信包不會隨 iOS 更新；更新 iOS 後可先還原再重新套用。

此描述檔針對台灣漫遊語音，不是日本當地上網 APN。赴日前可先還原；在日本使用行動數據時，依 ifmobile 提供的 APN 設定。

## 建置

需要 macOS、Xcode、[XcodeGen](https://github.com/yonaskolb/XcodeGen)、Rust 與 Python 3。本次使用 Xcode 27.2、Rust 1.99.1。

```sh
brew install xcodegen
rustup target add aarch64-apple-ios
./scripts/build.sh
```

第一次建置會下載 CarrierSelector 的電信包目錄（172 MB，存放在 `build/`），從中取出 App 需要的四個 Apple 電信包；這些檔案不放在 repo 裡。

未簽名 IPA 與 SHA-256 放在 `dist/`。App 的最低編譯目標為 iOS 18.0；實際修復範圍仍以上面的支援版本為準。

## 原理與來源

把 Apple 簽章的 `KDDI_BIGLOBE_LTE_only_jp` 電信包原封不動放進以這張 SIM 的 IMSI 與 ICCID 命名的資料夾，經 AFC 與 installation_proxy 安裝；iOS 只會把它用在這張 SIM。還原時送出 `Docomo_jp` 電信包並只清空其中的 `SupportedSIMs`，iOS 會刪除已綁定的電信包並拒收這一包。配對資料與修復紀錄只留在裝置上。

套用與還原的做法來自 [CarrierSelector](https://github.com/carrierselector/CarrierSelector) 與 [CarrierSelector-iOS](https://github.com/dreamw0rk/CarrierSelector-iOS)；配對與連線基於 [AirCard-iOS](https://github.com/Mak5er/AirCard-iOS) 與 [idevice](https://github.com/jkcoxson/idevice)。授權與修改說明見 [THIRD_PARTY.md](THIRD_PARTY.md)。
