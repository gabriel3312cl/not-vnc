import CoreGraphics
import CoreVideo
import CryptoKit
import Foundation

func log(_ s: String) { FileHandle.standardError.write(Data("[not-vnc] \(s)\n".utf8)) }

/// UDP, sesion cifrada, video y control. El estado se protege con `lock`.
final class Server {
    struct Options {
        var port = Wire.port
        var fps = 60
        var testPattern = false
        var dryInput = false
        var dropPercent = 0      // perdida simulada, solo para pruebas
    }
    private struct Session {
        let keys: SessionKeys
        var addr: sockaddr_in
        var lastRx: UInt64
        var rxCounter: UInt64?
        var inputNext: UInt32 = 0
        var mbps = 0
    }
    private struct Pending { let hello: Data; let reply: Data; let keys: SessionKeys }
    private struct Sent { let id: UInt32; let frame: EncodedFrame; let shards: Int }

    private let opt: Options
    private let psk: SymmetricKey
    private let fd: Int32
    private let lock = NSLock()
    private var session: Session?
    private var pending: [Pending] = []
    private var txCounter: UInt64 = 0
    private var frameID: UInt32 = 0
    private var history: [Sent] = []
    let injector: InputInjector
    private let videoQueue = DispatchQueue(label: "video", qos: .userInteractive)
    // Solo desde videoQueue:
    private var encoder: Encoder?
    private var lastBuffer: (CVPixelBuffer, UInt64)?
    private var lastEncode: UInt64 = 0
    private var wantKey = false
    private var pipeline: Task<Void, Never>?
    // Solo desde pipeline (en serie):
    private var source: FrameSource?
    private var activity: NSObjectProtocol?
    private let displayID = CGMainDisplayID()
    private var size = (w: 0, h: 0)
    private var outbox = [BlobSender(kind: Blob.clipboard), BlobSender(kind: Blob.cursor)]   // con lock
    private var inbox = BlobReceiver()                                                       // hilo de recepcion
    private let blobTimer = DispatchSource.makeTimerSource(queue: .global(qos: .userInitiated))
    var onStatus: ((String) -> Void)?
    var onSession: ((Bool) -> Void)?
    var onClipboard: ((Data) -> Void)?

    init(psk: SymmetricKey, options: Options) throws {
        self.psk = psk
        opt = options
        injector = InputInjector(display: displayID, dry: options.dryInput)
        fd = socket(AF_INET, SOCK_DGRAM, 0)
        for (o, v) in [(SO_SNDBUF, 4 << 20), (SO_RCVBUF, 1 << 20)] {
            var n = Int32(v)
            setsockopt(fd, SOL_SOCKET, o, &n, socklen_t(MemoryLayout<Int32>.size))
        }
        var tv = timeval(tv_sec: 0, tv_usec: 250_000)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        var a = sockaddr_in()
        a.sin_family = sa_family_t(AF_INET)
        a.sin_port = options.port.bigEndian
        a.sin_addr.s_addr = INADDR_ANY
        let r = withUnsafePointer(to: &a) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard fd >= 0, r == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno), userInfo: [
                NSLocalizedDescriptionKey: "No se pudo abrir UDP \(options.port): \(String(cString: strerror(errno)))"])
        }
    }

    func start() {
        let t = Thread { [self] in receiveLoop() }
        t.qualityOfService = .userInteractive
        t.start()
        blobTimer.schedule(deadline: .now(), repeating: .milliseconds(20))
        blobTimer.setEventHandler { [weak self] in self?.flushBlobs() }
        blobTimer.resume()
        log("escuchando en UDP \(opt.port)")
    }

    // MARK: Recepcion

    private func receiveLoop() {
        var buf = [UInt8](repeating: 0, count: 2048)
        while true {
            var from = sockaddr_in()
            var len = socklen_t(MemoryLayout<sockaddr_in>.size)
            let n = withUnsafeMutablePointer(to: &from) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { recvfrom(fd, &buf, buf.count, 0, $0, &len) }
            }
            if n > 0 { handle(Data(buf[0..<n]), from: from) }
            checkTimeout()
        }
    }

    private func checkTimeout() {
        lock.lock()
        let dead = session.map { nowMicros() - $0.lastRx > 5_000_000 } ?? false
        lock.unlock()
        if dead { endSession("sin respuesta del cliente") }
    }

    private func handle(_ d: Data, from: sockaddr_in) {
        if d[0] == 1 {
            if let p = pending.first(where: { $0.hello == d }) { send(p.reply, to: from); return }
            guard let (reply, keys) = Handshake.accept(d, psk: psk) else { return }
            pending.append(Pending(hello: d, reply: reply, keys: keys))
            if pending.count > 8 { pending.removeFirst() }
            send(reply, to: from)
            return
        }
        lock.lock()
        let current = session
        lock.unlock()
        if let s = current, let (c, p) = Sealed.open(d, key: s.keys.rx) {
            if let last = s.rxCounter, c <= last { return }
            lock.lock()
            session?.rxCounter = c
            session?.lastRx = nowMicros()
            session?.addr = from
            lock.unlock()
            message(p)
            return
        }
        for (i, p) in pending.enumerated() {
            guard let (c, plain) = Sealed.open(d, key: p.keys.rx) else { continue }
            pending.remove(at: i)
            if current != nil { endSession("reemplazado por otra conexion") }
            lock.lock()
            txCounter = 0
            history.removeAll()
            outbox = [BlobSender(kind: Blob.clipboard), BlobSender(kind: Blob.cursor)]
            inbox = BlobReceiver()
            session = Session(keys: p.keys, addr: from, lastRx: nowMicros(), rxCounter: c)
            lock.unlock()
            let ip = String(cString: inet_ntoa(from.sin_addr))
            log("cliente conectado: \(ip)")
            onStatus?("Conectado: \(ip)")
            onSession?(true)
            message(plain)
            return
        }
    }

    private func message(_ p: Data) {
        var r = Reader(p)
        switch r.get(UInt8.self) {
        case 1:
            guard let first = r.get(UInt32.self), let n = r.get(UInt8.self) else { return }
            for i in 0..<UInt32(n) {
                guard let t = r.get(UInt8.self), let a = r.get(UInt8.self), let x = r.get(UInt16.self),
                      let y = r.get(UInt16.self), r.get(UInt16.self) != nil else { return }
                lock.lock()
                let fresh = session?.inputNext == first &+ i
                if fresh { session?.inputNext &+= 1 }
                lock.unlock()
                if fresh { injector.apply(InputEvent(type: t, a: a, x: x, y: y)) }
            }
            pong(0)
        case 2:
            if let ts = r.get(UInt64.self) { pong(ts) }
        case 3:
            guard let id = r.get(UInt32.self), let n = r.get(UInt16.self) else { return }
            var idx: [Int] = []
            for _ in 0..<n { if let i = r.get(UInt16.self) { idx.append(Int(i)) } }
            resend(id, idx)
        case 4:
            videoQueue.async { [self] in keyframeNow() }
        case 5:
            endSession("el cliente cerro la conexion")
        case 6:
            guard let mbps = r.get(UInt16.self) else { return }
            lock.lock()
            let begin = session?.mbps == 0
            if begin { session?.mbps = min(max(Int(mbps), 2), 500) }
            let rate = session?.mbps ?? 0
            lock.unlock()
            if begin { startVideo(rate) }
        case 7:
            guard r.get(UInt8.self) == Blob.clipboard, let id = r.get(UInt32.self),
                  let i = r.get(UInt16.self), let n = r.get(UInt16.self) else { return }
            var a = Data([4, Blob.clipboard])
            a.put(id); a.put(i)
            lock.withLock { sendSealed(a) }
            if let d = inbox.push(id: id, index: Int(i), count: Int(n), data: Data(r.bytes[r.pos...])) { onClipboard?(d) }
        case 8:
            guard let k = r.get(UInt8.self), let id = r.get(UInt32.self), let i = r.get(UInt16.self),
                  Int(k) < outbox.count else { return }
            lock.withLock { outbox[Int(k)].ack(id, Int(i)) }
        default: break
        }
    }

    func sendBlob(_ kind: UInt8, _ d: Data) {
        lock.withLock { if session != nil { outbox[Int(kind)].set(d, now: nowMicros()) } }
        flushBlobs()
    }

    private func flushBlobs() {
        lock.withLock {
            guard session != nil else { return }
            for k in outbox.indices { for m in outbox[k].due(now: nowMicros()) { sendSealed(m) } }
        }
    }

    private func pong(_ ts: UInt64) {
        lock.lock()
        defer { lock.unlock() }
        guard let s = session else { return }
        var d = Data([2])
        d.put(ts); d.put(nowMicros()); d.put(s.inputNext); d.put(frameID)
        d.put(UInt16(size.w)); d.put(UInt16(size.h))
        sendSealed(d)
    }

    // MARK: Video

    /// Arranques y paradas de video, uno tras otro.
    private func enqueue(_ work: @escaping () async -> Void) {
        lock.withLock {
            let previous = pipeline
            pipeline = Task { await previous?.value; await work() }
        }
    }

    private func startVideo(_ mbps: Int) {
        enqueue { [self] in
            let src: FrameSource
            if opt.testPattern {
                src = TestSource(fps: opt.fps)
            } else {
                let s = ScreenSource(displayID: displayID, fps: opt.fps)
                s.onFailure = { [weak self] in self?.endSession("captura interrumpida") }
                src = s
            }
            source = src
            activity = ProcessInfo.processInfo.beginActivity(
                options: [.userInitiated, .idleDisplaySleepDisabled, .latencyCritical], reason: "Sesion remota")
            do {
                let enc = try Encoder(width: src.width, height: src.height, fps: opt.fps, mbps: mbps) { [weak self] in
                    self?.sendFrame($0)
                }
                lock.withLock { size = (src.width, src.height) }
                videoQueue.sync { encoder = enc; lastBuffer = nil; wantKey = false }
                try await src.start(queue: videoQueue) { [weak self] pb, t in
                    guard let self else { return }
                    lastBuffer = (pb, t)
                    lastEncode = nowMicros()
                    encoder?.encode(pb, captureMicros: t)
                }
                log("video \(src.width)x\(src.height) a \(opt.fps) fps, \(mbps) Mbps")
            } catch {
                log("no se pudo iniciar el video: \(error.localizedDescription)")
                onStatus?("Error: \(error.localizedDescription)")
                endSession("sin video")
            }
        }
    }

    /// Con la pantalla quieta no llegan frames: se recodifica el ultimo.
    private func keyframeNow() {
        encoder?.requestKeyframe()
        guard !wantKey else { return }
        wantKey = true
        let asked = nowMicros()
        videoQueue.asyncAfter(deadline: .now() + .milliseconds(20)) { [self] in
            wantKey = false
            if lastEncode < asked, let (pb, _) = lastBuffer { encoder?.encode(pb, captureMicros: nowMicros()) }
        }
    }

    private func sendFrame(_ f: EncodedFrame) {
        lock.lock()
        defer { lock.unlock() }
        guard session != nil else { return }
        frameID &+= 1
        let n = (f.data.count + Wire.shardPayload - 1) / Wire.shardPayload
        guard n <= Int(UInt16.max) else { return }
        let s = Sent(id: frameID, frame: f, shards: n)
        history.append(s)
        if history.count > 32 { history.removeFirst() }
        for i in 0..<n { sendShard(s, i) }
    }

    private func resend(_ id: UInt32, _ idx: [Int]) {
        lock.lock()
        defer { lock.unlock() }
        guard let s = history.first(where: { $0.id == id }) else { return }
        for i in idx.isEmpty ? Array(0..<s.shards) : idx where i < s.shards { sendShard(s, i) }
    }

    private func sendShard(_ s: Sent, _ i: Int) {
        var d = Data(capacity: Wire.maxDatagram)
        d.append(1)
        d.put(s.id); d.put(UInt16(i)); d.put(UInt16(s.shards))
        d.append(s.frame.keyframe ? 1 : 0)
        d.put(s.frame.captureMicros); d.put(s.frame.encodeMicros)
        let a = i * Wire.shardPayload
        d.append(s.frame.data[a..<min(a + Wire.shardPayload, s.frame.data.count)])
        if opt.dropPercent > 0, Int.random(in: 0..<100) < opt.dropPercent { return }
        sendSealed(d)
    }

    /// Requiere `lock`.
    private func sendSealed(_ d: Data) {
        guard let s = session else { return }
        txCounter += 1
        send(Sealed.seal(d, counter: txCounter, key: s.keys.tx), to: s.addr)
    }

    private func send(_ d: Data, to: sockaddr_in) {
        var a = to
        for _ in 0..<50 {
            let r = d.withUnsafeBytes { b in
                withUnsafePointer(to: &a) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                        sendto(fd, b.baseAddress, b.count, 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                    }
                }
            }
            if r >= 0 || errno != ENOBUFS { return }
            usleep(100)     // cola de la interfaz llena
        }
    }

    private func endSession(_ why: String) {
        lock.lock()
        let had = session != nil
        session = nil
        history.removeAll()
        lock.unlock()
        guard had else { return }
        log("sesion terminada: \(why)")
        onSession?(false)
        if !why.hasPrefix("sin video") { onStatus?("Esperando conexion") }
        injector.releaseAll()
        enqueue { [self] in
            await source?.stop()
            source = nil
            videoQueue.sync { encoder?.stop(); encoder = nil; lastBuffer = nil }
            if let a = activity { ProcessInfo.processInfo.endActivity(a); activity = nil }
        }
    }
}
