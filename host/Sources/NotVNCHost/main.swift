import AppKit
import ApplicationServices

var options = Server.Options()
var keyPath: String?
var headless = false
var args = CommandLine.arguments.dropFirst()
func fail(_ s: String) -> Never { log(s); exit(1) }
func number(_ name: String, _ range: ClosedRange<Int>) -> Int {
    guard let s = args.popFirst(), let v = Int(s), range.contains(v) else {
        fail("\(name) necesita un numero entre \(range.lowerBound) y \(range.upperBound)")
    }
    return v
}
while let a = args.popFirst() {
    switch a {
    case "--port": options.port = UInt16(number(a, 1...65535))
    case "--fps": options.fps = number(a, 10...120)
    case "--key-file": keyPath = args.popFirst()
    case "--headless": headless = true
    case "--test-pattern": options.testPattern = true
    case "--dry-input": options.dryInput = true
    case "--drop": options.dropPercent = number(a, 0...50)
    default: fail("""
        opcion desconocida: \(a)
        uso: NotVNCHost [--port N] [--fps N] [--key-file RUTA] [--headless] [--test-pattern] [--dry-input] [--drop %]
        """)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var item: NSStatusItem?
    private let status = NSMenuItem(title: "Esperando conexion", action: nil, keyEquivalent: "")
    private var server: Server?
    private var share: Share?
    private static let shortcutsKey = "atajosWindows"

    func applicationDidFinishLaunching(_: Notification) {
        if !options.testPattern, !CGPreflightScreenCaptureAccess() {
            log("falta el permiso de Grabacion de pantalla")
            CGRequestScreenCaptureAccess()
        }
        if !options.dryInput {
            let prompt = [kAXTrustedCheckOptionPrompt.takeUnretainedValue(): true] as CFDictionary
            if !AXIsProcessTrustedWithOptions(prompt) { log("falta el permiso de Accesibilidad") }
        }
        do {
            let s = try Server(psk: KeyStore.load(from: keyPath), options: options)
            s.onStatus = { [status] t in DispatchQueue.main.async { status.title = t } }
            let sh = Share(server: s, dry: options.dryInput)
            s.onSession = { on in DispatchQueue.main.async { on ? sh.start() : sh.stop() } }
            s.onClipboard = { d in DispatchQueue.main.async { sh.receive(d) } }
            share = sh
            UserDefaults.standard.register(defaults: [Self.shortcutsKey: true])
            s.injector.setShortcuts(windows: UserDefaults.standard.bool(forKey: Self.shortcutsKey))
            s.injector.setFront(NSWorkspace.shared.frontmostApplication?.bundleIdentifier)
            NSWorkspace.shared.notificationCenter.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
            ) { [injector = s.injector] n in
                let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
                injector.setFront(app?.bundleIdentifier)
            }
            s.start()
            server = s
        } catch {
            log(error.localizedDescription)
            if headless { exit(1) }
            status.title = "Error: \(error.localizedDescription)"
        }
        guard !headless else { return }
        let i = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        i.button?.image = NSImage(systemSymbolName: "display", accessibilityDescription: "not-vnc")
        let menu = NSMenu()
        menu.addItem(status)
        menu.addItem(.separator())
        menu.addItem(withTitle: "Copiar clave", action: #selector(copyKey), keyEquivalent: "").target = self
        let keys = menu.addItem(withTitle: "Atajos de Windows (Ctrl como Command)", action: #selector(toggleShortcuts(_:)), keyEquivalent: "")
        keys.target = self
        keys.state = UserDefaults.standard.bool(forKey: Self.shortcutsKey) ? .on : .off
        menu.addItem(withTitle: "Salir", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        i.menu = menu
        item = i
    }

    @objc private func toggleShortcuts(_ item: NSMenuItem) {
        let on = item.state == .off
        item.state = on ? .on : .off
        UserDefaults.standard.set(on, forKey: Self.shortcutsKey)
        server?.injector.setShortcuts(windows: on)
    }

    @objc private func copyKey() {
        let file = keyPath.map { URL(fileURLWithPath: $0) } ?? KeyStore.url
        guard let k = try? String(contentsOf: file, encoding: .utf8) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(k, forType: .string)
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.setActivationPolicy(.accessory)
app.delegate = delegate
app.run()
