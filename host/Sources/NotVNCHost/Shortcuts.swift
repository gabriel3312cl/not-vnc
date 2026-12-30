import AppKit
import CoreGraphics

/// Traduce atajos de Windows a los de macOS. Recibe keycodes de macOS por posicion fisica.
/// Ctrl izquierdo actua como Command; Ctrl derecho siempre es Control.
enum Shortcuts {
    private static let ctrlL: UInt16 = 59, ctrlR: UInt16 = 62
    static let modifiers: [UInt16: CGEventFlags] = [
        55: .maskCommand, 54: .maskCommand, 56: .maskShift, 60: .maskShift,
        58: .maskAlternate, 61: .maskAlternate, ctrlL: .maskControl, ctrlR: .maskControl,
    ]
    private static let terminals: Set<String> = [
        "com.apple.Terminal", "com.googlecode.iterm2", "com.mitchellh.ghostty", "net.kovidgoyal.kitty",
        "org.alacritty", "io.alacritty", "com.github.wez.wezterm", "dev.warp.Warp-Stable", "co.zeit.hyper",
    ]
    static func isTerminal(_ bundleID: String?) -> Bool { bundleID.map(terminals.contains) ?? false }

    /// Modificadores vigentes, para teclas, clics y scroll.
    static func flags(_ held: Set<UInt16>, windows: Bool, terminal: Bool) -> CGEventFlags {
        var f: CGEventFlags = []
        let asCommand = windows && !terminal && held.contains(ctrlL)
        for k in held {
            guard var m = modifiers[k] else { continue }
            if asCommand {
                if k == ctrlL { m = .maskCommand }
                if k == 55 { m = .maskAlternate }        // Ctrl+Alt -> Command+Option
            }
            f.insert(m)
        }
        return f
    }

    static func translate(_ code: UInt16, held: Set<UInt16>, windows: Bool, terminal: Bool) -> (code: UInt16, flags: CGEventFlags) {
        let f = flags(held, windows: windows, terminal: terminal)
        guard windows else { return (code, f) }
        if modifiers[code] != nil { return (code == ctrlL && !terminal ? 55 : code, f) }
        let shift = f.intersection(.maskShift)
        if terminal {
            // Ctrl+Shift+C/V copian y pegan; Ctrl+C sigue interrumpiendo
            if [8, 9].contains(code), held.contains(ctrlL), f == [.maskControl, .maskShift] { return (code, .maskCommand) }
            return (code, f)
        }
        let plain = f.subtracting(.maskShift).isEmpty
        if plain {
            switch code {
            case 115: return (0, shift.union(.maskControl))     // Inicio -> principio de linea
            case 119: return (14, shift.union(.maskControl))    // Fin -> final de linea
            default: return (code, f)
            }
        }
        if code == 118, held.contains(55), !held.contains(ctrlL), f == .maskCommand { return (13, f) }  // Alt+F4 -> cerrar ventana
        guard held.contains(ctrlL), f.subtracting(.maskShift) == .maskCommand else { return (code, f) }
        switch code {
        case 123, 124, 51, 117: return (code, shift.union(.maskAlternate))  // mover o borrar por palabra
        case 115: return (126, f)                                           // Ctrl+Inicio -> principio del documento
        case 119: return (125, f)                                           // Ctrl+Fin -> final
        case 48, 49, 50: return (code, shift.union(.maskControl))           // Tab, Espacio y ` usan Control tambien en Mac
        case 14 where shift.isEmpty: return (0, f)                          // Ctrl+E -> seleccionar todo
        case 16 where shift.isEmpty: return (6, [.maskCommand, .maskShift]) // Ctrl+Y -> rehacer
        case 4 where shift.isEmpty: return (3, [.maskCommand, .maskAlternate]) // Ctrl+H -> reemplazar (Cmd+H oculta la app)
        default: return (code, f)
        }
    }
}
