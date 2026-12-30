import AppKit

/// Vigila el portapapeles y el cursor mientras hay un cliente. Todo en el hilo principal.
final class Share {
    private weak var server: Server?
    private let dry: Bool
    private var timer: Timer?
    private var ticks = 0
    private var clipSeen = 0
    private var cursorSeen = Data()

    init(server: Server, dry: Bool) {
        self.server = server
        self.dry = dry
    }

    func start() {
        stop()
        clipSeen = NSPasteboard.general.changeCount     // no enviar lo copiado antes de conectar
        cursorSeen = Data()
        let t = Timer(timeInterval: 1.0 / 30, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }
    func stop() { timer?.invalidate(); timer = nil }

    func receive(_ text: Data) {
        if dry {        // pruebas: devuelve el texto sin tocar el portapapeles real
            log("portapapeles recibido: \(text.count) bytes")
            server?.sendBlob(Blob.clipboard, text)
            return
        }
        guard let s = String(data: text, encoding: .utf8) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
        clipSeen = NSPasteboard.general.changeCount
    }

    private func tick() {
        ticks += 1
        if let c = cursor(), c != cursorSeen {
            cursorSeen = c
            server?.sendBlob(Blob.cursor, c)
        }
        if !dry, ticks % 6 == 0 { clipboard() }
    }

    private func clipboard() {
        let pb = NSPasteboard.general
        guard pb.changeCount != clipSeen else { return }
        clipSeen = pb.changeCount
        // Los gestores de contrasenas marcan asi lo que no debe copiarse a otro sitio
        let secret = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"]
        guard !(pb.types ?? []).contains(where: { secret.contains($0.rawValue) }) else { return }
        guard let s = pb.string(forType: .string), !s.isEmpty else { return }
        let d = Data(s.utf8)
        if d.count > Blob.maxBytes { log("portapapeles demasiado grande (\(d.count) bytes)"); return }
        server?.sendBlob(Blob.clipboard, d)
    }

    private func cursor() -> Data? {
        guard let c = NSCursor.currentSystem else { return nil }
        let size = c.image.size
        let scale = CGDisplayCopyDisplayMode(CGMainDisplayID()).map { CGFloat($0.pixelWidth) / CGFloat($0.width) } ?? 2
        let w = Int((size.width * scale).rounded()), h = Int((size.height * scale).rounded())
        guard (1...256).contains(w), (1...256).contains(h) else { return nil }
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let ok = px.withUnsafeMutableBytes { b -> Bool in
            guard let ctx = CGContext(
                data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
            else { return false }
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
            c.image.draw(in: NSRect(x: 0, y: 0, width: w, height: h))
            NSGraphicsContext.restoreGraphicsState()
            return true
        }
        guard ok else { return nil }
        var d = Data()
        d.put(UInt16(clamping: Int(c.hotSpot.x * scale))); d.put(UInt16(clamping: Int(c.hotSpot.y * scale)))
        d.put(UInt16(w)); d.put(UInt16(h))
        d.append(contentsOf: px)
        return d
    }
}
