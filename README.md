# not-vnc

Control remoto de un Mac desde Windows, con baja latencia y sin servicios de terceros.

- `host/`: app de barra de menús para macOS 14+ (Swift, ScreenCaptureKit, HEVC por hardware).
- `client/`: ventana para Windows con GPU NVIDIA (Rust, NVDEC, Direct3D 11).
- `docs/protocol.md`: protocolo UDP cifrado.
- `bench/`: pruebas de codificador y de C frente a ensamblador.

## 1. Mac

```bash
./host/build.sh && open host/build/not-vnc.app
```

1. Autoriza **Grabación de pantalla** y **Accesibilidad** en Ajustes > Privacidad y seguridad, y vuelve a abrir la app.
2. Si el firewall pregunta, permite las conexiones entrantes.
3. En el icono de la barra de menús, elige **Copiar clave**.

Sin una identidad de firma, macOS pide los permisos de nuevo tras cada compilación. Para evitarlo:
`NOTVNC_SIGN_ID="nombre de tu identidad" ./host/build.sh` (se listan con `security find-identity -v -p codesigning`).

## 2. Windows

Requisitos en el PC: Windows 10 u 11 y el driver de NVIDIA. El `.exe` se genera en el Mac:

```bash
brew install mingw-w64 && rustup target add x86_64-pc-windows-gnu
./client/build-windows.sh IP_DEL_MAC
```

Copia `dist/not-vnc-windows` al PC y abre `conectar.bat` (pantalla completa) o `conectar-ventana.bat`. También se puede compilar en el PC con Rust y las
Build Tools de Visual Studio: `cargo build --release` dentro de `client`, con la clave en `key.txt` junto al `.exe`.

La clave da control total del Mac: no la envíes por canales públicos. Para cambiarla, cierra la app y borra
`~/Library/Application Support/not-vnc/key.txt`; al abrir se crea otra.

### Atajos (Ctrl+Alt+Shift + tecla)

| Tecla | Acción |
|---|---|
| Q | Salir |
| F | Pantalla completa o ventana |
| S | Mostrar u ocultar la latencia |
| Z | Ajustar a la ventana o 1:1 |

### Teclado

Con **Atajos de Windows** activado en el menú del Mac (por defecto):

| En el PC | En el Mac |
|---|---|
| Ctrl + C, V, X, Z, S, F, T, W... | Command + la misma tecla |
| Ctrl+A o Ctrl+E | Seleccionar todo |
| Ctrl+Y | Rehacer |
| Ctrl+H | Reemplazar (Command+Option+F) |
| Ctrl+flechas, Ctrl+Retroceso, Ctrl+Supr | Mover o borrar por palabra |
| Inicio, Fin | Principio y final de línea |
| Ctrl+Inicio, Ctrl+Fin | Principio y final del documento |
| Ctrl+clic | Command+clic |
| Alt+Tab, Alt+F4 | Cambiar de app, cerrar ventana |

Ctrl derecho siempre es Control. En las apps de terminal, Ctrl no cambia, y Ctrl+Shift+C/V copian y pegan.
Los terminales integrados en otras apps no se detectan: ahí usa Ctrl derecho+C para interrumpir.

Alt = Command, Windows = Option, AltGr = Option derecha. Usa en el Mac la misma distribución que en el PC.

### Portapapeles

Lo copiado en el Mac pasa al PC al momento. Lo copiado en el PC pasa al Mac cuando la ventana de not-vnc está activa.
No se envía lo que un gestor de contraseñas marca como privado. Si macOS pregunta por el acceso al portapapeles, elige
permitir siempre en Ajustes > Privacidad y seguridad.

### Opciones

`--host` se puede repetir: gana la primera IP que responda, con ventaja para la primera (pon ahí la de LAN).
El bitrate inicial es 150 Mbps si la respuesta tarda menos de 12 ms, y 30 si no; `--mbps N` lo fija.

## Diagnóstico sin Windows

```bash
host/build/not-vnc.app/Contents/MacOS/NotVNCHost --headless --test-pattern --dry-input --drop 2
cd client && cargo run --release -- --host 127.0.0.1 --key-file "$HOME/Library/Application Support/not-vnc/key.txt" --headless --seconds 10
```

## Límites de esta versión

- Una pantalla (la principal), sin audio. El portapapeles solo lleva texto, hasta 1,1 MB.
- No controla la pantalla de inicio de sesión ni el Mac tras reiniciar.
- El bitrate no se adapta durante la sesión. Para WAN usa WireGuard; no abras el puerto 47800 a internet.

## Desarrollo

```bash
swift test --package-path host
cargo test --manifest-path client/Cargo.toml
```

Para contribuir, lee [CONTRIBUTING.md](CONTRIBUTING.md).

## Licencia

[MITNC-1.0](LICENSE): MIT con una exclusión para Anthropic y sus sistemas. No es una licencia aprobada por la OSI.
