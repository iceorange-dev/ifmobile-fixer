import SwiftUI

@main struct IFMobileApp: App {
    var body: some Scene { WindowGroup { MainView() } }
}

struct MainView: View {
    @State private var model = Model()
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color(.systemGroupedBackground))
                .navigationTitle("ifmobile")
        }
        .animation(.smooth, value: model.screen)
        .task { model.start() }
        .onChange(of: phase) { if phase == .active { model.returned() } }
    }

    @ViewBuilder private var content: some View {
        switch model.screen {
        case .tunnel: TunnelStep()
        case .pairing:
            Step(
                symbol: "iphone.badge.checkmark", title: "與這支手機配對",
                text: "只需要做一次。開始後到「設定」選擇 ifmobile Helper，再輸入這裡顯示的配對碼。"
            ) {
                Button("開始配對", systemImage: "link") { model.run(.pair) }.buttonStyle(.glassProminent)
            }
        case .busy(let text): Step(symbol: "simcard.2.fill", title: text) {}
        case .choosing:
            Step(
                symbol: "gear", title: "到「設定」選擇 ifmobile Helper",
                text: "在「隱私權與安全性 → 開發者模式」最下方。"
            ) {
                Button("取消", role: .cancel) { model.cancel() }.buttonStyle(.glass)
            }
        case .pin(let code):
            Step(symbol: "lock.iphone", title: "在「設定」輸入這組配對碼") {
                Text(code).font(.system(.largeTitle, design: .rounded, weight: .bold)).monospacedDigit()
                    .scaleEffect(1.6).padding()
                Button("取消", role: .cancel) { model.cancel() }.buttonStyle(.glass)
            }
        case .phone(let sims): PhoneView(sims: sims, model: model)
        case .failed(let message, let detail):
            Step(symbol: "exclamationmark.triangle.fill", title: "沒有完成", text: message) {
                Button("再試一次", systemImage: "arrow.clockwise") { model.start() }
                    .buttonStyle(.glassProminent)
                Button("重新配對", systemImage: "link") { model.run(.pair) }.buttonStyle(.glass)
                ShareLink("分享錯誤內容", item: detail)
            }
        }
    }
}

/// One thing at a time: what it is about and what the user can do.
struct Step<Actions: View>: View {
    let symbol: String
    let title: String
    var text = ""
    @ViewBuilder let actions: Actions

    var body: some View {
        ContentUnavailableView {
            Label {
                Text(title)
            } icon: {
                Image(systemName: symbol).foregroundStyle(.tint).symbolEffect(.pulse, isActive: text.isEmpty)
            }
        } description: {
            Text(text)
        } actions: {
            actions.controlSize(.large)
        }
    }
}

/// Offers the configuration to the WireGuard app.
struct TunnelStep: View {
    private let configuration = Bundle.main.url(forResource: "ifmobile", withExtension: "conf")
    private let store = URL(string: "https://apps.apple.com/app/id1441195209")

    var body: some View {
        Step(
            symbol: "network", title: "開啟 WireGuard 通道",
            text: "第一次使用時按「加入設定」並選擇 WireGuard，再到 WireGuard 開啟 ifmobile。通道只連回這支手機。"
        ) {
            if let configuration, let store {
                ShareLink(item: configuration) { Label("加入設定", systemImage: "plus") }
                    .buttonStyle(.glassProminent)
                Link("取得 WireGuard", destination: store).buttonStyle(.glass)
            }
        }
    }
}
