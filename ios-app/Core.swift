import Foundation

/// What the app asks of the Rust core. The cases match `Command` in rust-core/src/lib.rs.
enum Command: Encodable, Equatable {
    case pair
    case profile
    case read
    case repair(slot: SIM.Slot)
    case restore(slot: SIM.Slot)
}

/// What the core answers. The cases match `Event` in rust-core/src/lib.rs.
enum Event: Decodable {
    case advertise(name: String, port: Int32, txt: [String: String])
    case pin(code: String)
    case paired
    case restarting
    case open(url: URL)
    case phone(sims: [SIM])
    case failed(message: String, detail: String)
}

struct SIM: Decodable, Equatable, Identifiable {
    enum Slot: String, Codable {
        case one = "kOne"
        case two = "kTwo"
    }
    enum Condition: String, Decodable {
        case other, broken, unsupported, outdated, repaired
    }
    var slot: Slot
    var condition: Condition
    var bundle: String
    var version: String
    var id: Slot { slot }
}

enum Core {
    /// Kept out of backups: it opens this phone's device services.
    static let pairing: URL = {
        var folder = URL.applicationSupportDirectory.appending(path: "Pairing")
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? folder.setResourceValues(values)
        return folder.appending(path: "ifmobile_pairing.plist")
    }()

    /// Runs one command. The events end when the core is done.
    static func run(_ command: Command) -> AsyncStream<Event> {
        let json = String(decoding: (try? JSONEncoder().encode(command)) ?? Data(), as: UTF8.self)
        let (events, sink) = AsyncStream.makeStream(of: Event.self)
        let context = Unmanaged.passRetained(Sink(events: sink)).toOpaque()
        im_run(json, pairing.path, receive, context)
        return events
    }

    private final class Sink: Sendable {
        let events: AsyncStream<Event>.Continuation
        init(events: AsyncStream<Event>.Continuation) { self.events = events }
    }

    private static let receive: @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>?) -> Void = {
        let sink = Unmanaged<Sink>.fromOpaque($0)
        guard let json = $1.map({ String(cString: $0) }) else {
            sink.takeRetainedValue().events.finish()
            return
        }
        let event = try? JSONDecoder().decode(Event.self, from: Data(json.utf8))
        sink.takeUnretainedValue().events.yield(
            event ?? .failed(message: "App 內部的資料格式不符", detail: json))
    }
}
