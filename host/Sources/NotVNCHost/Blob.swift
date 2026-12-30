import Foundation

/// Envio fiable de bloques pequenos. Formato en docs/protocol.md.
enum Blob {
    static let clipboard: UInt8 = 0
    static let cursor: UInt8 = 1
    static let chunk = 1100
    static let maxBytes = chunk * 1000
}

struct BlobSender {
    let kind: UInt8
    private(set) var id: UInt32 = 0
    private var data = Data()
    private var sentAt: [UInt64?] = []       // nil = con acuse
    private var expires: UInt64 = 0

    init(kind: UInt8) { self.kind = kind }

    mutating func set(_ d: Data, now: UInt64) {
        guard d.count <= Blob.maxBytes else { return }
        id += 1
        data = d
        sentAt = Array(repeating: 0, count: max(1, (d.count + Blob.chunk - 1) / Blob.chunk))
        expires = now + 10_000_000
    }
    mutating func ack(_ id: UInt32, _ i: Int) {
        if id == self.id, sentAt.indices.contains(i) { sentAt[i] = nil }
    }
    /// Fragmentos por enviar ahora, con un tope por ronda.
    mutating func due(now: UInt64) -> [Data] {
        guard now < expires else { return [] }
        var out: [Data] = []
        for i in sentAt.indices where out.count < 48 {
            guard let t = sentAt[i], now - t > 150_000 else { continue }
            sentAt[i] = now
            var m = Data([3, kind])
            m.put(id); m.put(UInt16(i)); m.put(UInt16(sentAt.count))
            let a = i * Blob.chunk
            m.append(data[a..<min(a + Blob.chunk, data.count)])
            out.append(m)
        }
        return out
    }
}

struct BlobReceiver {
    private var id: UInt32 = 0
    private var parts: [Data?] = []

    /// Devuelve el bloque al completarse, una sola vez.
    mutating func push(id: UInt32, index: Int, count: Int, data: Data) -> Data? {
        guard id >= self.id, id > 0, count > 0, count <= 1000, index < count else { return nil }
        if id > self.id { self.id = id; parts = Array(repeating: nil, count: count) }
        guard parts.count == count, parts[index] == nil else { return nil }
        parts[index] = data
        guard !parts.contains(where: { $0 == nil }) else { return nil }
        return parts.reduce(into: Data()) { $0.append($1!) }
    }
}
