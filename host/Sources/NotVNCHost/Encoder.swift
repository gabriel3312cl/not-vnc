import CoreMedia
import Foundation
import VideoToolbox

struct EncodedFrame {
    let data: Data          // Annex B
    let keyframe: Bool
    let captureMicros: UInt64
    let encodeMicros: UInt32
}

/// HEVC por hardware, sin reordenar frames. No es thread-safe: usar desde una sola cola.
final class Encoder {
    private var session: VTCompressionSession?
    private var index: Int64 = 0
    private var forceKey = true
    private let output: (EncodedFrame) -> Void

    init(width: Int, height: Int, fps: Int, mbps: Int, output: @escaping (EncodedFrame) -> Void) throws {
        self.output = output
        let spec = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true] as CFDictionary
        var s: VTCompressionSession?
        let st = VTCompressionSessionCreate(
            allocator: nil, width: Int32(width), height: Int32(height), codecType: kCMVideoCodecType_HEVC,
            encoderSpecification: spec, imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: nil, refcon: nil, compressionSessionOut: &s)
        guard st == noErr, let s else {
            throw NSError(domain: "VideoToolbox", code: Int(st), userInfo: [
                NSLocalizedDescriptionKey: "Codificador HEVC no disponible (\(st))"])
        }
        let props: [CFString: Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality: true,
            kVTCompressionPropertyKey_ProfileLevel: kVTProfileLevel_HEVC_Main_AutoLevel,
            kVTCompressionPropertyKey_AverageBitRate: mbps * 1_000_000,
            kVTCompressionPropertyKey_ExpectedFrameRate: fps,
            kVTCompressionPropertyKey_MaxKeyFrameInterval: 1_000_000,
            kVTCompressionPropertyKey_ColorPrimaries: kCMFormatDescriptionColorPrimaries_ITU_R_709_2,
            kVTCompressionPropertyKey_TransferFunction: kCMFormatDescriptionTransferFunction_sRGB,
            kVTCompressionPropertyKey_YCbCrMatrix: kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2,
        ]
        for (k, v) in props {
            let e = VTSessionSetProperty(s, key: k, value: v as CFTypeRef)
            if e != noErr { log("aviso: \(k) no aplicado (\(e))") }
        }
        VTCompressionSessionPrepareToEncodeFrames(s)
        session = s
    }

    func requestKeyframe() { forceKey = true }

    func encode(_ pb: CVPixelBuffer, captureMicros: UInt64) {
        guard let session else { return }
        let opts = forceKey ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary : nil
        forceKey = false
        let start = nowMicros()
        index += 1
        let out = output
        let st = VTCompressionSessionEncodeFrame(
            session, imageBuffer: pb, presentationTimeStamp: CMTime(value: index, timescale: 60),
            duration: .invalid, frameProperties: opts, infoFlagsOut: nil
        ) { status, _, sample in
            guard status == noErr, let sample, let (data, key) = Encoder.annexB(sample) else {
                log("frame sin codificar (\(status))")
                return
            }
            out(EncodedFrame(data: data, keyframe: key, captureMicros: captureMicros,
                             encodeMicros: UInt32(clamping: nowMicros() - start)))
        }
        if st != noErr { forceKey = true; log("error al codificar (\(st))") }
    }

    func stop() {
        guard let s = session else { return }
        session = nil
        VTCompressionSessionCompleteFrames(s, untilPresentationTimeStamp: .invalid)
        VTCompressionSessionInvalidate(s)
    }

    private static func annexB(_ s: CMSampleBuffer) -> (Data, Bool)? {
        guard let block = CMSampleBufferGetDataBuffer(s) else { return nil }
        let att = CMSampleBufferGetSampleAttachmentsArray(s, createIfNecessary: false) as? [[CFString: Any]]
        let key = !(att?.first?[kCMSampleAttachmentKey_NotSync] as? Bool ?? false)
        let code: [UInt8] = [0, 0, 0, 1]
        let len = CMBlockBufferGetDataLength(block)
        var out = Data(capacity: len + 512)
        if key, let f = CMSampleBufferGetFormatDescription(s) {
            var count = 0
            CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                f, parameterSetIndex: 0, parameterSetPointerOut: nil, parameterSetSizeOut: nil,
                parameterSetCountOut: &count, nalUnitHeaderLengthOut: nil)
            for i in 0..<count {
                var p: UnsafePointer<UInt8>?
                var n = 0
                guard CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                    f, parameterSetIndex: i, parameterSetPointerOut: &p, parameterSetSizeOut: &n,
                    parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil) == noErr, let p else { return nil }
                out.append(contentsOf: code)
                out.append(p, count: n)
            }
        }
        var raw = [UInt8](repeating: 0, count: len)
        guard CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: len, destination: &raw) == noErr else { return nil }
        var i = 0
        while i + 4 <= len {
            let n = Int(raw[i]) << 24 | Int(raw[i + 1]) << 16 | Int(raw[i + 2]) << 8 | Int(raw[i + 3])
            i += 4
            guard n > 0, i + n <= len else { return nil }
            out.append(contentsOf: code)
            raw.withUnsafeBufferPointer { out.append($0.baseAddress! + i, count: n) }
            i += n
        }
        return (out, key)
    }
}
