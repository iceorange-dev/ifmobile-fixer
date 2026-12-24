import UIKit

/// Everything the app can show.
enum Screen: Equatable {
    case tunnel
    case pairing
    case busy(String)
    case choosing
    case pin(String)
    case phone([SIM])
    case failed(message: String, detail: String)
}

@MainActor @Observable final class Model {
    private(set) var screen = Screen.busy("")
    private var work: Task<Void, Never>?
    private var service: NetService?

    /// Shows what is still missing, or reads the phone if nothing is.
    func start() {
        if !im_tunnel() {
            screen = .tunnel
        } else if !FileManager.default.fileExists(atPath: Core.pairing.path) {
            screen = .pairing
        } else {
            run(.read)
        }
    }

    /// The user may just have done what was missing.
    func returned() {
        switch screen {
        case .tunnel, .pairing, .failed: start()
        case .busy, .choosing, .pin, .phone: break
        }
    }

    /// The core stops by itself later; nobody listens to it any more.
    func cancel() {
        work?.cancel()
        start()
    }

    func run(_ command: Command) {
        switch command {
        case .pair: screen = .busy("正在準備配對…")
        case .read: screen = .busy("正在讀取 SIM…")
        case .repair: screen = .busy("正在修復，約需幾秒…")
        case .restore: screen = .busy("正在移除修復設定…")
        case .profile: break
        }
        work = Task {
            let awake = command == .read ? nil : KeepAlive()
            for await event in Core.run(command) { show(event) }
            service?.stop()
            withExtendedLifetime(awake) {}
        }
    }

    private func show(_ event: Event) {
        switch event {
        case .advertise(let name, let port, let txt):
            service = NetService(
                domain: "", type: "_remotepairing-pairable-host._tcp", name: name, port: port)
            service?.setTXTRecord(NetService.data(fromTXTRecord: txt.mapValues { Data($0.utf8) }))
            service?.publish()
            screen = .choosing
        case .pin(let code): screen = .pin(code)
        case .paired: start()
        case .restarting: screen = .busy("已還原，手機正在重新開機…")
        case .open(let url): UIApplication.shared.open(url)
        case .phone(let sims): screen = .phone(sims)
        case .failed(let message, let detail):
            // The phone may quote a path with the SIM's identifiers.
            screen = .failed(message: message, detail: detail.replacing(/\d{11,}/, with: "…"))
        }
    }
}
