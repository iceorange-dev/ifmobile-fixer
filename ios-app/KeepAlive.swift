import AVFAudio

/// Plays silence for as long as it exists, so the app goes on working while the
/// user is in Settings or Safari.
@MainActor final class KeepAlive {
    private let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()

    init?() {
        let format = AVAudioFormat(standardFormatWithSampleRate: 44_100, channels: 1)
        guard let format, let silence = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 44_100)
        else { return nil }
        silence.frameLength = silence.frameCapacity
        silence.floatChannelData?.pointee.update(repeating: 0, count: Int(silence.frameLength))
        engine.attach(player)
        do {
            try AVAudioSession.sharedInstance().setCategory(.playback, options: .mixWithOthers)
            try AVAudioSession.sharedInstance().setActive(true)
            try engine.connectNode(player, to: engine.mainMixerNode, format: format)
            try engine.start()
            player.scheduleBuffer(silence, at: nil, options: .loops)
            try player.playAudio()
        } catch {
            return nil
        }
    }

    isolated deinit {
        engine.stop()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
