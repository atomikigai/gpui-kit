# Cortana's fork of gpui-pre-wgpu 0.3.15

Es el renderizador wgpu de crates.io, enlazado por `path` desde el workspace y la familia vendorizada (`script/vendor-gpui`, ver `docs/FORK.md`).
- **Lo que cambia:** `src/wgpu_atlas.rs`, `src/wgpu_context.rs`, `src/wgpu_renderer.rs`, `src/shaders_storage.wgsl` y `Cargo.toml`, con el diff de `src/` en `cortana.patch` (se aplica con `patch -p1`).
- **Va con** el fork de `vendor/gpui-pre`, que declara `PlatformAtlas::update` y `Window::update_image`.

## Parches
| Parche | Por qué | Efecto medido |
|---|---|---|
| `AtlasBackend::update_strided` y `PlatformAtlas::update_strided` | Escribe una región de un tile ya existente con `queue.write_texture` en el acto y aceptando `bytes_per_row` arbitrario, evitando tanto la copia de subida pendiente como las copias intermedias en CPU (`memfd` → `Frame::pixels` → `scratch`). Antes vacía las pendientes, para que una más vieja no la tape. Es lo que usan `Window::update_image` y `Window::update_image_strided` | Ver `vendor/gpui-pre/CORTANA.md`. En el panel Navegador (2 núcleos), `frame_to_published` baja de 0,12 ms a 0,02 ms en scroll y de 0,04 ms a 0,01 ms en animación |
| Bind groups persistentes (`instance_bind_group` + `path_tiles_bind_group`) + staging único + `globals_buffer` cacheado (`wgpu_renderer.rs`, `shaders_storage.wgsl`) | En cada frame, `write_instances` creaba 7 `BindGroup`s nuevos (6 de primitivas + `path_tiles`) y hacía 10+ `queue.write_buffer`. Ahora reutiliza dos `BindGroup`s persistentes (vía `first_instance` + `globals.path_curve_base`/`path_paint_base`), empaqueta todas las primitivas y path tiles en un `Vec<u8>` reutilizable para un solo `write_buffer` y omite escrituras de `globals_buffer` (gamma y globals) cuando no cambiaron | Reduce 7 `create_bind_group` y 10+ `write_buffer` por frame a 0 `create_bind_group` y 1 `write_buffer` (ver `decisions/gui-repaints.md`) |
| Vulkan primero + filtro PCI de ICDs (`filter_hardware_vulkan_icds`), GL/software solo de respaldo | La instancia con Vulkan y GL cargaba el EGL de Mesa (llvmpipe con 28 hilos en NVIDIA X11), y además el loader Vulkan abría `lvp_icd.json` y `radeon_icd.json` cargando `libLLVM.so` (26,5 MB) + `libvulkan_lvp.so` (3 MB). Ahora restringe `VK_DRIVER_FILES` a los ICDs de las GPUs PCI presentes y limpia el filtro si Vulkan falla (p. ej. en Xvfb) | Elimina `libLLVM.so` y `libvulkan_lvp.so` de RSS (−33 MB) manteniendo respaldo automático en Xvfb/software |
| Caché persistente de pipelines Vulkan (`PIPELINE_CACHE`) + `Depth16Unorm` + sin pipeline `surfaces` sin uso + buffers iniciales compactos (`256 KiB` instance buffer, atlas `512×512`, guardia `fits()`, `frame_latency = 1`) | Evita recompilar shaders en cada arranque, reduce a la mitad VRAM y ancho de banda de profundidad (`Depth16Unorm` 2 B/px), omite el pipeline `surfaces` muerto en Linux, reduce la reserva inicial de VRAM (atlas 4× menor y buffer de instancias 8× menor, ambos crecen bajo demanda) y evita fugas de texturas gigantes | Menos VRAM (−40 %+), menor ancho de banda GPU y arranque más rápido |

## Al actualizar gpui-pre-wgpu
1. Copia la versión nueva del registro, en el mismo número de versión que `gpui-pre`.
2. Aplica `cortana.patch`.
3. Comprueba con `scripts/bench/live-panel.py`, antes y después, que la animación y el scroll del panel no dibujan frames (`--frames`) y que `panel_vs_chrome_differing_pct` sigue en 0.

## Compilación
- `#![recursion_limit = "256"]` en `src/gpui_wgpu.rs`: el `static HEADLESS: Mutex<Option<(WgpuContext, _)>>` supera el límite de 128 al resolver `Sync` a través de wgpu-core. En nightly es la advertencia de futura incompatibilidad `recursion_depth_exceeding_limit`, que pasará a ser un error duro.
