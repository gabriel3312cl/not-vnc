import CryptoKit
import Foundation

enum Wire {
    static let port: UInt16 = 47800
    static let maxDatagram = 1200
    static let magic = Data("NVNC1".utf8)
    static let videoHeader = 22
    /// 9 de cabecera + 16 de tag + cabecera de video
    static let shardPayload = maxDatagram - 9 - 16 - videoHeader
}

func nowMicros() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000 }

extension Data {
    mutating func put<T: FixedWidthInteger>(_ v: T) {
        Swift.withUnsafeBytes(of: v.littleEndian) { append(contentsOf: $0) }
    }
}

/// Lector con limites: devuelve nil si faltan bytes.
struct Reader {
    let bytes: [UInt8]
    var pos = 0
    init(_ d: Data) { bytes = [UInt8](d) }
    mutating func get<T: FixedWidthInteger>(_: T.Type) -> T? {
        let n = MemoryLayout<T>.size
        guard pos + n <= bytes.count else { return nil }
        var v: T = 0
        for i in 0..<n { v |= T(truncatingIfNeeded: bytes[pos + i]) << T(8 * i) }
        pos += n
        return v
    }
}

struct SessionKeys {
    let rx: SymmetricKey
    let tx: SymmetricKey
}

enum Handshake {
    /// Valida el ClientHello y devuelve la respuesta y las claves.
    static func accept(_ d: Data, psk: SymmetricKey) -> (reply: Data, keys: SessionKeys)? {
        let d = Data(d)
        guard d.count == 70, d[0] == 1, d[1..<6] == Wire.magic else { return nil }
        guard HMAC<SHA256>.isValidAuthenticationCode(
            d[38..<70], authenticating: Data("c".utf8) + d[0..<38], using: psk) else { return nil }
        let cpub = Data(d[6..<38])
        let priv = Curve25519.KeyAgreement.PrivateKey()
        let spub = priv.publicKey.rawRepresentation
        guard let peer = try? Curve25519.KeyAgreement.PublicKey(rawRepresentation: cpub),
              let dh = try? priv.sharedSecretFromKeyAgreement(with: peer) else { return nil }
        var head = Data([2]) + Wire.magic + spub
        head.append(contentsOf: HMAC<SHA256>.authenticationCode(
            for: Data("s".utf8) + head + cpub, using: psk))
        let okm = dh.hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: psk.withUnsafeBytes { Data($0) },
            sharedInfo: Data("not-vnc v1".utf8) + cpub + spub, outputByteCount: 64)
        let k = okm.withUnsafeBytes { Data($0) }
        return (head, SessionKeys(rx: SymmetricKey(data: k[0..<32]), tx: SymmetricKey(data: k[32..<64])))
    }
}

enum Sealed {
    private static func nonce(_ c: UInt64) -> ChaChaPoly.Nonce {
        var n = Data(count: 4)
        n.put(c)
        return try! ChaChaPoly.Nonce(data: n)
    }
    static func seal(_ plain: Data, counter: UInt64, key: SymmetricKey) -> Data {
        var out = Data([4])
        out.put(counter)
        let box = try! ChaChaPoly.seal(plain, using: key, nonce: nonce(counter), authenticating: out)
        out.append(box.ciphertext)
        out.append(box.tag)
        return out
    }
    static func open(_ d: Data, key: SymmetricKey) -> (UInt64, Data)? {
        let d = Data(d)
        guard d.count >= 26, d[0] == 3 else { return nil }
        var r = Reader(Data(d[1..<9]))
        guard let c = r.get(UInt64.self),
              let box = try? ChaChaPoly.SealedBox(
                nonce: nonce(c), ciphertext: d[9..<(d.count - 16)], tag: d[(d.count - 16)...]),
              let p = try? ChaChaPoly.open(box, using: key, authenticating: d[0..<9]) else { return nil }
        return (c, p)
    }
}

enum KeyStore {
    static var url: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/not-vnc/key.txt")
    }
    /// Lee la clave o crea una nueva, legible solo por el usuario.
    static func load(from path: String?) throws -> SymmetricKey {
        let file = path.map { URL(fileURLWithPath: $0) } ?? url
        if let s = try? String(contentsOf: file, encoding: .utf8) {
            guard let k = Data(hex: s.trimmingCharacters(in: .whitespacesAndNewlines)), k.count == 32 else {
                throw NSError(domain: "not-vnc", code: 1, userInfo: [
                    NSLocalizedDescriptionKey: "La clave de \(file.path) no es valida (64 digitos hex)"])
            }
            return SymmetricKey(data: k)
        }
        let key = SymmetricKey(size: .bits256)
        let hex = key.withUnsafeBytes { $0.map { String(format: "%02x", $0) }.joined() }
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        guard FileManager.default.createFile(
            atPath: file.path, contents: Data(hex.utf8), attributes: [.posixPermissions: 0o600]) else {
            throw NSError(domain: "not-vnc", code: 2, userInfo: [
                NSLocalizedDescriptionKey: "No se pudo crear \(file.path)"])
        }
        return key
    }
}

extension Data {
    init?(hex: String) {
        let c = Array(hex.utf8)
        guard c.count % 2 == 0 else { return nil }
        func nib(_ b: UInt8) -> UInt8? {
            switch b {
            case 48...57: return b - 48
            case 97...102: return b - 87
            case 65...70: return b - 55
            default: return nil
            }
        }
        var out = Data(capacity: c.count / 2)
        for i in stride(from: 0, to: c.count, by: 2) {
            guard let h = nib(c[i]), let l = nib(c[i + 1]) else { return nil }
            out.append(h << 4 | l)
        }
        self = out
    }
}
