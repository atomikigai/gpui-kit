# Cortana's fork of gpui-pre-linux 0.3.15

Es el backend Linux de GPUI de crates.io, enlazado por `path` desde el workspace y la familia vendorizada (`script/vendor-gpui`, ver `docs/FORK.md`).
- **Lo que cambia en el código:** `src/linux/dispatcher.rs`, con el diff completo en `cortana.patch` (se aplica con `patch -p1`).

## Parches
| Parche | Por qué | Efecto |
|---|---|---|
| Pool de hilos `Worker-*` acotado a `[2, 4]` (ajustable con `GPUI_BACKGROUND_THREADS`) | `LinuxDispatcher::new` lanzaba `available_parallelism()` hilos (16–28 en escritorios modernos) al arrancar, consumiendo pilas y arenas de glibc aunque la GUI esté en reposo | Menos hilos ociosos (−12 en 16 núcleos) y menor memoria privada sin afectar la fluidez |

## Al actualizar gpui-pre-linux
1. Copia la versión nueva del registro, en el mismo número de versión que `gpui-pre`.
2. Aplica `cortana.patch`.
3. Comprueba el número de hilos en reposo y las pruebas E2E de la GUI.
