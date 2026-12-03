# Cortana's fork of accesskit_atspi_common 0.21.1

Es el `accesskit_atspi_common` de crates.io, enlazado por `path` desde `vendor/accesskit_unix` (ver `docs/FORK.md`). Traduce el árbol de AccessKit a objetos AT-SPI en Linux.

- **Lo que cambia:** solo `src/node.rs`, con el diff completo en `cortana.patch` (se aplica con `patch -p1`).

## Parche
| Parche | Por qué | Efecto |
|---|---|---|
| `expanded` de AccessKit pasa a los estados AT-SPI `Expandable` y `Expanded` o `Collapsed` | La versión 0.21.1 no traduce `Node::is_expanded`: un combobox, un menú, un nodo de árbol o un acordeón abiertos se anunciaban cerrados a Orca y a cualquier cliente AT-SPI | Los lectores de pantalla y los e2e ven `[expanded]` al abrir `Combobox`, `Select`, `DatePicker`, `Accordion` o `Tree`; el cambio emite `StateChanged` porque los eventos salen de la diferencia de estados |

## Al actualizar accesskit_atspi_common
1. Copia la versión nueva del registro sin `.cargo_vcs_info.json`.
2. Aplica `cortana.patch`, si la versión nueva aún no traduce `expanded`.
3. Comprueba con `cortana display do 'click combobox "…"' 'expect combobox "…" [expanded]'` en la galería.
