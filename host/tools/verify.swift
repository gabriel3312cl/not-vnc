// Decodifica un volcado .h265 del cliente (--dump) y guarda el ultimo frame como PNG.
// uso: swift host/tools/verify.swift video.h265 salida.png
import CoreImage
import Foundation
import VideoToolbox
let d = [UInt8](try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
var starts: [Int] = [], i = 0
while i + 4 <= d.count { if d[i] == 0, d[i+1] == 0, d[i+2] == 0, d[i+3] == 1 { starts.append(i); i += 4 } else { i += 1 } }
var sets: [[UInt8]] = [], fmt: CMFormatDescription?, session: VTDecompressionSession?
var ok = 0, bad = 0, last: CVImageBuffer?
for (n, s) in starts.enumerated() {
    let nal = Array(d[(s + 4)..<(n + 1 < starts.count ? starts[n + 1] : d.count)])
    let type = (nal[0] >> 1) & 0x3f
    if type == 32 { sets = [] }
    if (32...34).contains(type) { sets.append(nal); continue }
    if type > 31 { continue }
    if fmt == nil, sets.count >= 3 {
        let p = sets.map { s -> UnsafePointer<UInt8> in let b = UnsafeMutablePointer<UInt8>.allocate(capacity: s.count); b.initialize(from: s, count: s.count); return UnsafePointer(b) }
        CMVideoFormatDescriptionCreateFromHEVCParameterSets(allocator: nil, parameterSetCount: p.count, parameterSetPointers: p, parameterSetSizes: sets.map(\.count), nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &fmt)
        VTDecompressionSessionCreate(allocator: nil, formatDescription: fmt!, decoderSpecification: nil, imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &session)
    }
    guard let fmt, let session else { bad += 1; continue }
    let len = UInt32(nal.count).bigEndian
    let bytes = withUnsafeBytes(of: len) { Array($0) } + nal
    var bb: CMBlockBuffer?, sb: CMSampleBuffer?, size = bytes.count
    CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: size, blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: size, flags: 0, blockBufferOut: &bb)
    CMBlockBufferReplaceDataBytes(with: bytes, blockBuffer: bb!, offsetIntoDestination: 0, dataLength: size)
    CMSampleBufferCreateReady(allocator: nil, dataBuffer: bb, formatDescription: fmt, sampleCount: 1, sampleTimingEntryCount: 0, sampleTimingArray: nil, sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sb)
    VTDecompressionSessionDecodeFrame(session, sampleBuffer: sb!, flags: [], infoFlagsOut: nil) { st, _, img, _, _ in if st == noErr, let img { ok += 1; last = img } else { bad += 1 } }
}
if let session { VTDecompressionSessionWaitForAsynchronousFrames(session) }
print("slices decodificados: \(ok), con error: \(bad)")
if let last, CommandLine.arguments.count > 2 {
    let im = CIImage(cvImageBuffer: last)
    print("tamano: \(im.extent.size)")
    try CIContext().writePNGRepresentation(of: im, to: URL(fileURLWithPath: CommandLine.arguments[2]), format: .RGBA8, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!)
}
