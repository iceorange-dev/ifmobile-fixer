import SwiftUI

/// One card per SIM: below each other, or next to each other on the inner display.
struct PhoneView: View {
    let sims: [SIM]
    let model: Model
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        let column = GridItem(spacing: 16, alignment: .top)
        ScrollView {
            VStack(spacing: 16) {
                LazyVGrid(columns: Array(repeating: column, count: width == .regular ? 2 : 1), spacing: 16) {
                    ForEach(sims) { SIMCard(sim: $0, model: model) }
                }
                ProfileCard(model: model)
            }
        }
        .controlSize(.large)
        .contentMargins(16, for: .scrollContent)
        .toolbar { Button("重新讀取", systemImage: "arrow.clockwise") { model.run(.read) } }
    }
}

struct SIMCard: View {
    let sim: SIM
    let model: Model
    @State private var confirming = false

    var body: some View {
        let look = sim.condition.look
        VStack(alignment: .leading, spacing: 12) {
            Text(sim.slot == .one ? "SIM 1" : "SIM 2").font(.caption.bold()).foregroundStyle(.secondary)
            Label {
                Text(look.title)
            } icon: {
                Image(systemName: look.symbol).foregroundStyle(look.tint)
            }
            .font(.title2.bold())
            Text(look.text).font(.subheadline)
            Text(verbatim: "\(sim.bundle.replacing("com.apple.", with: "")) \(sim.version)")
                .font(.caption.monospaced()).foregroundStyle(.secondary)
            if sim.condition == .broken || sim.condition == .outdated {
                Button {
                    model.run(.repair(slot: sim.slot))
                } label: {
                    Label("修復語音", systemImage: "wrench.and.screwdriver").frame(maxWidth: .infinity)
                }
                .buttonStyle(.glassProminent)
            }
            if sim.condition == .repaired || sim.condition == .outdated {
                Button {
                    confirming = true
                } label: {
                    Label("還原並重新開機", systemImage: "arrow.uturn.backward").frame(maxWidth: .infinity)
                }
                .buttonStyle(.glass)
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(look.tint.opacity(0.15), in: SIMOutline())
        .confirmationDialog("還原後手機會立即重新開機", isPresented: $confirming, titleVisibility: .visible) {
            Button("還原並重新開機", role: .destructive) { model.run(.restore(slot: sim.slot)) }
        }
    }
}

struct ProfileCard: View {
    let model: Model

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("漫遊語音描述檔", systemImage: "doc.badge.gearshape").font(.headline)
            Text("修復後安裝一次。先把行動數據切到 ifmobile 並關閉它的數據漫遊，裝好再切回來。").font(.subheadline)
            Button("安裝描述檔", systemImage: "arrow.down") { model.run(.profile) }.buttonStyle(.glass)
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(.secondarySystemGroupedBackground), in: .rect(cornerRadius: 24))
    }
}

/// The outline of a SIM card, with one corner cut off.
struct SIMOutline: Shape {
    func path(in rect: CGRect) -> Path {
        let corner = Path { path in
            path.move(to: CGPoint(x: rect.maxX - 36, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY + 36))
            path.closeSubpath()
        }
        return Path(roundedRect: rect, cornerRadius: 24).subtracting(corner)
    }
}

/// How a card presents the condition of its SIM.
struct Look {
    var title: String
    var text: String
    var symbol: String
    var tint: Color
}

extension SIM.Condition {
    var look: Look {
        switch self {
        case .other:
            Look(title: "其他門號", text: "不受影響。", symbol: "simcard", tint: .gray)
        case .broken:
            Look(
                title: "ifmobile 尚未修復", text: "在台灣有訊號，但無法撥號。", symbol: "phone.down.circle.fill", tint: .orange
            )
        case .unsupported:
            Look(
                title: "ifmobile 無法修復", text: "App 還不支援這個機型或 iOS 版本。", symbol: "xmark.circle.fill", tint: .red
            )
        case .outdated:
            Look(
                title: "ifmobile 需要更新", text: "修復設定與這版 iOS 不同。", symbol: "arrow.clockwise.circle.fill",
                tint: .orange)
        case .repaired:
            Look(title: "ifmobile 已修復", text: "收到訊號後就能撥號。", symbol: "checkmark.circle.fill", tint: .green)
        }
    }
}
