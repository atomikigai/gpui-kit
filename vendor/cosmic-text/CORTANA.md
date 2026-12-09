# Cortana's fork of cosmic-text 0.19.0

Es el `cosmic-text` de crates.io, enlazado por `path` desde `vendor/gpui-pre-wgpu` y `crates/html` (ver `docs/FORK.md`). GPUI lo usa en Linux para el shaping de texto.

- **Lo que se quitó:** `tests/`, `benches/`, `fonts/`, `sample/`, `screenshots/` y sus secciones `[[test]]` y `[[bench]]`.
- **Lo que cambia en el código:** `src/shape.rs` y `src/font/mod.rs`, con el diff completo en `cortana.patch` (se aplica con `patch -p1`).

## Parche
| Parche | Por qué | Efecto medido |
|---|---|---|
| El bucle de fuentes de respaldo salta las fuentes cuyo `cmap` no tiene ninguno de los caracteres que faltan (`Font::covers`) | Si la fuente principal no tiene un carácter, cosmic-text prueba las fuentes del sistema una a una, y por cada una crea un plan de shaping de harfrust y da forma a la línea entera. En Cortana, las líneas con «✓» y «✗» en Geist Medium creaban ~49 planes por tecla al escribir (1946 en 40 teclas) | Una línea con «✓» o «✗» en Geist Medium: de 520–970 µs a 41–63 µs (×11, 15 de 15 pares más rápidos). Si la primera fuente de respaldo ya cubre el carácter, la comprobación añade ~3 µs |

Microbenchmark: `ShapeLine::new` del original contra el parcheado en el mismo binario, intercalados, con las fuentes Geist de Cortana y las del sistema (1132 en la máquina de medida).

## Al actualizar cosmic-text
1. Copia la versión nueva del registro sin `tests/`, `benches/`, `fonts/`, `sample/` ni `screenshots/`, y quita sus `[[test]]` y `[[bench]]`.
2. Aplica `cortana.patch`, si la versión nueva aún prueba cada fuente de respaldo sin mirar su `cmap`.
3. Ejecuta `script/vendor-gpui --check`.
