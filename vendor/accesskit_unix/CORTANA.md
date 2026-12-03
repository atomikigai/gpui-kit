# Cortana's fork of accesskit_unix 0.24.1

Es el `accesskit_unix` de crates.io, enlazado por `path` desde el workspace y la familia vendorizada (`script/vendor-gpui`, ver `docs/FORK.md`). Lo usa GPUI (`gpui-pre-linux`) para publicar el árbol de accesibilidad de sus ventanas por AT-SPI.

- **Lo que cambia:** solo `src/context.rs`, con el diff completo en `cortana.patch` (se aplica con `patch -p1`).

## Parche
| Parche | Por qué | Efecto |
|---|---|---|
| Con `AT_SPI_BUS_ADDRESS` definida, el adaptador se activa en ese bus al arrancar y deja de seguir `org.a11y.Status.IsEnabled` | AccessKit solo publicaba el árbol si la sesión del usuario tenía la accesibilidad activada. Cortana lanza las apps de sus pantallas privadas con un bus AT-SPI propio en `AT_SPI_BUS_ADDRESS`: pedir ese bus ya es pedir el árbol, y no hace falta cambiar nada en el escritorio del usuario | `cortana display snapshot`, `display do` y los e2e ven `cortana-gui` y cualquier app GPUI por selector. Fuera de las pantallas de Cortana nada cambia: sin la variable, el comportamiento es el original |

## Al actualizar accesskit_unix
1. Copia la versión nueva del registro sin `.cargo_vcs_info.json`.
2. Aplica `cortana.patch`.
3. Comprueba con `cortana display snapshot` sobre `cortana-gui` en una pantalla privada.
