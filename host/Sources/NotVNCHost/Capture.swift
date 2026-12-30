import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

/// Entrega buffers NV12 con su hora de captura (reloj de nowMicros).
protocol FrameSource: AnyObject {
    var width: Int { get }
    var height: Int { get }
    func start(queue: DispatchQueue, _ handler: @escaping (CVPixelBuffer, UInt64) -> Void) async throws
    func stop() async
}

final class ScreenSource: NSObject, FrameSource, SCStreamOutput, SCStreamDelegate {
    let width: Int
    let height: Int
    private let fps: Int
    private let displayID: CGDirectDisplayID
    private var stream: SCStream?
    private var handler: ((CVPixelBuffer, UInt64) -> Void)?
    var onFailure: (() -> Void)?

    init(displayID: CGDirectDisplayID, fps: Int) {
        self.displayID = displayID
        self.fps = fps
        let mode = CGDisplayCopyDisplayMode(displayID)
        // HEVC 4:2:0 necesita dimensiones pares
        width = (mode?.pixelWidth ?? CGDisplayPixelsWide(displayID)) & ~1
        height = (mode?.pixelHeight ?? CGDisplayPixelsHigh(displayID)) & ~1
    }

    func start(queue: DispatchQueue, _ handler: @escaping (CVPixelBuffer, UInt64) -> Void) async throws {
        self.handler = handler
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = content.displays.first(where: { $0.displayID == displayID }) else {
            throw NSError(domain: "not-vnc", code: 3, userInfo: [NSLocalizedDescriptionKey: "Pantalla no encontrada"])
        }
        let c = SCStreamConfiguration()
        c.width = width
        c.height = height
        c.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        c.colorMatrix = CGDisplayStream.yCbCrMatrix_ITU_R_709_2
        c.colorSpaceName = CGColorSpace.sRGB
        c.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(fps))
        c.queueDepth = 5
        c.showsCursor = false   // el cursor lo dibuja el cliente
        let s = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: c, delegate: self)
        try s.addStreamOutput(self, type: .screen, sampleHandlerQueue: queue)
        try await s.startCapture()
        stream = s
    }

    func stop() async {
        let s = stream
        stream = nil
        try? await s?.stopCapture()
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, let pb = CMSampleBufferGetImageBuffer(sb),
              let a = (CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              let raw = a[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete else { return }
        let pts = CMSampleBufferGetPresentationTimeStamp(sb)
        let now = nowMicros()
        let t = pts.isNumeric ? UInt64(max(0, pts.seconds * 1e6)) : now
        // Si el reloj no coincide, usar el instante de llegada
        handler?(pb, t <= now && now - t < 1_000_000 ? t : now)
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        log("la captura se detuvo: \(error.localizedDescription)")
        if self.stream === stream { self.stream = nil; onFailure?() }
    }
}

/// Patron sintetico para probar red y codificador sin permiso de grabacion.
final class TestSource: FrameSource {
    let width = 3024, height = 1964
    private let fps: Int
    private var timer: DispatchSourceTimer?
    private var frames: [CVPixelBuffer] = []
    init(fps: Int) { self.fps = fps }

    func start(queue: DispatchQueue, _ handler: @escaping (CVPixelBuffer, UInt64) -> Void) async throws {
        if frames.isEmpty { for i in 0..<30 { frames.append(draw(i)) } }
        let t = DispatchSource.makeTimerSource(flags: .strict, queue: queue)
        var n = 0
        t.schedule(deadline: .now(), repeating: 1.0 / Double(fps), leeway: .microseconds(100))
        t.setEventHandler { [frames] in handler(frames[n % frames.count], nowMicros()); n += 1 }
        t.resume()
        timer = t
    }
    func stop() async { timer?.cancel(); timer = nil }

    private func draw(_ i: Int) -> CVPixelBuffer {
        var out: CVPixelBuffer?
        CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                            [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &out)
        let pb = out!
        CVPixelBufferLockBaseAddress(pb, [])
        let y = CVPixelBufferGetBaseAddressOfPlane(pb, 0)!.assumingMemoryBound(to: UInt8.self)
        let c = CVPixelBufferGetBaseAddressOfPlane(pb, 1)!.assumingMemoryBound(to: UInt8.self)
        let ys = CVPixelBufferGetBytesPerRowOfPlane(pb, 0), cs = CVPixelBufferGetBytesPerRowOfPlane(pb, 1)
        for r in 0..<height {
            for x in 0..<width {
                let yy = r + i * 12
                var h = UInt32(truncatingIfNeeded: (x / 3) &* 73_856_093 ^ (yy / 3) &* 19_349_663)
                h = (h ^ (h >> 13)) &* 0x5bd1_e995
                let ink = yy % 36 < 24 && x % 18 < 14 && (h >> 15) & 1 == 1
                y[r * ys + x] = ink ? 46 : 229
            }
        }
        for r in 0..<height / 2 {
            for x in 0..<width / 2 {   // franjas: azul, rojo, gris
                let (u, v): (UInt8, UInt8) = x < 200 ? (200, 110) : x < 400 ? (110, 200) : (128, 128)
                c[r * cs + 2 * x] = u
                c[r * cs + 2 * x + 1] = v
            }
        }
        CVPixelBufferUnlockBaseAddress(pb, [])
        return pb
    }
}
