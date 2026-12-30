# Protocolo not-vnc v1

UDP, puerto 47800. Enteros en little-endian. Datagramas de hasta 1200 bytes.

## Handshake (clave compartida de 32 bytes + X25519)

| Mensaje | Contenido |
|---|---|
| ClientHello | `01` `"NVNC1"` `cpub[32]` `HMAC(psk, "c" + 38 bytes previos)` |
| ServerHello | `02` `"NVNC1"` `spub[32]` `HMAC(psk, "s" + 38 bytes previos + cpub)` |

Claves: `HKDF-SHA256(ikm = X25519, salt = psk, info = "not-vnc v1" + cpub + spub, 64 bytes)`:
los primeros 32 cifran cliente→host y los otros 32 host→cliente. Las claves efímeras dan
secreto hacia adelante. El host no cambia de sesión hasta recibir un paquete válido con las
claves nuevas, así que repetir un ClientHello antiguo no desconecta a nadie. A un hello
inválido no se le responde.

## Datos

`tipo[1]` (`03` cliente, `04` host) + `contador u64` + ChaCha20-Poly1305 (nonce = 4 ceros + contador, AAD = los 9 bytes previos).
El host exige contador creciente.

Host → cliente (primer byte del contenido):
- `1` video: `frame u32, shard u16, shards u16, flags u8 (1 = keyframe), captura_us u64, encode_us u32, datos`
- `2` pong: `ts_cliente u64, ts_host u64, input_ack u32, ultimo_frame u32, ancho u16, alto u16`

- `3` bloque, `4` acuse (ver abajo)

Cliente → host:
- `1` input: `primer_seq u32, n u8, n eventos de 8 bytes`. Se reenvían hasta recibir `input_ack`; el host los aplica una vez y en orden.
- `2` ping: `ts u64`
- `3` nack: `frame u32, n u16, n índices u16` (n = 0: el frame entero)
- `4` pedir keyframe
- `5` cerrar
- `6` iniciar: `mbps u16`
- `7` bloque, `8` acuse (ver abajo)

Evento: `tipo u8, a u8, x u16, y u16, 0 u16`
- `0` mover: x, y absolutos 0..65535
- `1` botón: a = botón (0 izq, 1 der, 2 central) | 0x80 si baja; x, y
- `2` scroll: x, y como i16, 120 = un paso
- `3` tecla: a = 0 suelta, 1 pulsa, 2 repite; x = keycode de macOS
- `4` soltar todo

Bloques (portapapeles y cursor, en ambos sentidos): `clase u8, id u32, indice u16, total u16, datos`.
Cada fragmento se reenvía hasta recibir su acuse (`clase u8, id u32, indice u16`) o hasta 10 s. Un id mayor de la
misma clase reemplaza al anterior. Máximo 1000 fragmentos de 1100 bytes.
- clase `0`: texto del portapapeles en UTF-8, con saltos `\n`
- clase `1` (solo host): cursor, `hot_x u16, hot_y u16, ancho u16, alto u16, BGRA premultiplicado`, en píxeles del video

Los frames se entregan en orden. Los huecos se piden con nack; si no llegan a tiempo, se pide un keyframe.
