import AppKit
import CoreGraphics
import Foundation

struct InputEvent {
    let type: UInt8, a: UInt8, x: UInt16, y: UInt16
}

/// Inyecta mouse y teclado.
final class InputInjector {
    private let display: CGDirectDisplayID
    private let dry: Bool
    private let lock = NSRecursiveLock()
    private let source = CGEventSource(stateID: .hidSystemState)
    private var pos = CGPoint.zero
    private var buttons: Set<Int> = []
    private var keys: Set<UInt16> = []
    private var posted: [UInt16: UInt16] = [:]      // tecla fisica -> tecla enviada, para soltar la misma
    private var caps = false
    private var windows = true
    private var terminal = false
    private var lastClick = (button: -1, time: UInt64(0), pos: CGPoint.zero, count: Int64(0))
    private var scrollRest = (x: 0.0, y: 0.0)

    private static let allMods: CGEventFlags = [.maskCommand, .maskShift, .maskAlternate, .maskControl, .maskAlphaShift]

    init(display: CGDirectDisplayID, dry: Bool) {
        self.display = display
        self.dry = dry
    }

    func setShortcuts(windows: Bool) { lock.withLock { self.windows = windows } }
    func setFront(_ bundleID: String?) { lock.withLock { terminal = Shortcuts.isTerminal(bundleID) } }

    private var flags: CGEventFlags {
        Shortcuts.flags(keys, windows: windows, terminal: terminal)
    }

    func apply(_ e: InputEvent) {
        lock.lock()
        defer { lock.unlock() }
        if dry { log("input tipo=\(e.type) a=\(e.a) x=\(e.x) y=\(e.y)"); return }
        switch e.type {
        case 0: move(e)
        case 1: move(e); button(Int(e.a & 0x7f), down: e.a & 0x80 != 0)
        case 2: scroll(Int16(bitPattern: e.x), Int16(bitPattern: e.y))
        case 3: key(e.x, down: e.a != 0, isRepeat: e.a == 2)
        case 4: releaseAll()
        default: break
        }
    }

    func releaseAll() {
        lock.lock()
        defer { lock.unlock() }
        guard !dry else { return }
        for b in buttons { button(b, down: false) }
        for k in keys { key(k, down: false, isRepeat: false) }
    }

    private func move(_ e: InputEvent) {
        let r = CGDisplayBounds(display)
        let p = CGPoint(x: r.minX + CGFloat(e.x) / 65535 * (r.width - 1),
                        y: r.minY + CGFloat(e.y) / 65535 * (r.height - 1))
        let d = CGPoint(x: p.x - pos.x, y: p.y - pos.y)
        guard d != .zero else { return }
        pos = p
        let type: CGEventType = buttons.contains(0) ? .leftMouseDragged
            : buttons.contains(1) ? .rightMouseDragged : buttons.isEmpty ? .mouseMoved : .otherMouseDragged
        let b = buttons.min() ?? 0
        let ev = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: p,
                         mouseButton: CGMouseButton(rawValue: UInt32(b)) ?? .left)
        ev?.setIntegerValueField(.mouseEventDeltaX, value: Int64(d.x.rounded()))
        ev?.setIntegerValueField(.mouseEventDeltaY, value: Int64(d.y.rounded()))
        post(ev)
    }

    private func button(_ b: Int, down: Bool) {
        guard b < 5, down != buttons.contains(b) else { return }
        if down {
            let now = nowMicros()
            let near = hypot(pos.x - lastClick.pos.x, pos.y - lastClick.pos.y) < 5
            let fast = now - lastClick.time < UInt64(NSEvent.doubleClickInterval * 1e6)
            let n = lastClick.button == b && near && fast ? lastClick.count + 1 : 1
            lastClick = (b, now, pos, n)
            buttons.insert(b)
        } else {
            buttons.remove(b)
        }
        let type: CGEventType = b == 0 ? (down ? .leftMouseDown : .leftMouseUp)
            : b == 1 ? (down ? .rightMouseDown : .rightMouseUp) : (down ? .otherMouseDown : .otherMouseUp)
        let ev = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: pos,
                         mouseButton: CGMouseButton(rawValue: UInt32(b)) ?? .center)
        ev?.setIntegerValueField(.mouseEventButtonNumber, value: Int64(b))
        ev?.setIntegerValueField(.mouseEventClickState, value: lastClick.count)
        post(ev)
    }

    private func scroll(_ x: Int16, _ y: Int16) {
        scrollRest.x += Double(x) / 120 * 60     // 60 px por paso de rueda
        scrollRest.y += Double(y) / 120 * 60
        let px = scrollRest.x.rounded(.towardZero), py = scrollRest.y.rounded(.towardZero)
        scrollRest.x -= px
        scrollRest.y -= py
        post(CGEvent(scrollWheelEvent2Source: source, units: .pixel, wheelCount: 2,
                     wheel1: Int32(py), wheel2: Int32(-px), wheel3: 0))
    }

    private func key(_ code: UInt16, down: Bool, isRepeat: Bool) {
        guard code < 128 else { return }
        if down { keys.insert(code) } else { guard keys.remove(code) != nil else { return } }
        if code == 57 {                          // Bloq Mayus se lleva como estado propio
            if down && !isRepeat { caps.toggle() }
            return
        }
        if isRepeat, Shortcuts.modifiers[code] != nil { return }
        let t = Shortcuts.translate(code, held: keys, windows: windows, terminal: terminal)
        let out = down ? t.code : posted.removeValue(forKey: code) ?? t.code
        if down { posted[code] = out }
        let ev = CGEvent(keyboardEventSource: source, virtualKey: out, keyDown: down)
        if isRepeat { ev?.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
        post(ev, t.flags)
    }

    private func post(_ ev: CGEvent?, _ mods: CGEventFlags? = nil) {
        guard let ev else { return }
        ev.flags = ev.flags.subtracting(Self.allMods).union(mods ?? flags).union(caps ? .maskAlphaShift : [])   // conserva Fn/numerico
        ev.post(tap: .cghidEventTap)
    }
}
