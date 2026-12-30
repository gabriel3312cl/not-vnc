import CoreGraphics
import XCTest
@testable import NotVNCHost

final class ShortcutsTests: XCTestCase {
    private func check(_ code: UInt16, _ held: Set<UInt16>, _ want: UInt16, _ flags: CGEventFlags,
                       windows: Bool = true, terminal: Bool = false, line: UInt = #line) {
        let r = Shortcuts.translate(code, held: held.union([code]), windows: windows, terminal: terminal)
        XCTAssertEqual(r.code, want, line: line)
        XCTAssertEqual(r.flags, flags, line: line)
    }
    func testCommon() {
        for k: UInt16 in [0, 8, 9, 7, 6, 1, 3, 17, 13] { check(k, [59], k, .maskCommand) }   // A C V X Z S F T W
        check(14, [59], 0, .maskCommand)                              // Ctrl+E
        check(16, [59], 6, [.maskCommand, .maskShift])                // Ctrl+Y
        check(6, [59, 56], 6, [.maskCommand, .maskShift])             // Ctrl+Shift+Z
        check(123, [59, 56], 123, [.maskAlternate, .maskShift])       // Ctrl+Shift+Izq
        check(51, [59], 51, .maskAlternate)                           // Ctrl+Retroceso
        check(48, [59], 48, .maskControl)                             // Ctrl+Tab
        check(48, [55], 48, .maskCommand)                             // Alt+Tab
        check(118, [55], 13, .maskCommand)                            // Alt+F4
        check(115, [56], 0, [.maskControl, .maskShift])               // Shift+Inicio
        check(9, [55], 9, .maskCommand)                               // Alt+V sigue valiendo
        check(8, [59, 55], 8, [.maskCommand, .maskAlternate])         // Ctrl+Alt+C
        check(59, [], 55, .maskCommand)
    }
    func testUntouched() {
        check(8, [62], 8, .maskControl)                               // Ctrl derecho
        check(0, [], 0, [])
        check(19, [61], 19, .maskAlternate)                           // AltGr+2
        check(8, [59], 8, .maskControl, windows: false)
        check(115, [], 115, [], windows: false)
    }
    func testTerminal() {
        check(8, [59], 8, .maskControl, terminal: true)
        check(9, [59, 56], 9, .maskCommand, terminal: true)
        check(0, [59], 0, .maskControl, terminal: true)
        check(115, [], 115, [], terminal: true)
        check(59, [], 59, .maskControl, terminal: true)
    }
}
