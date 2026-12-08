# MPC-RS — Arquitectura de Renderizado y Resize Fluido en Linux (X11 + GNOME/Mutter + NVIDIA)

## Resumen

`mpc-rs` es un reproductor de video nativo en Rust diseñado para ofrecer arranque instantáneo, decodificación por GPU (`nvdec`/`auto-safe`), cero parpadeo negro y redimensionado fluido a 60+ FPS en ventanas sin bordes (*frameless*) bajo **X11 + GNOME/Mutter + NVIDIA**.

## Stack Técnico

- **Ventana y entrada:** `SDL2` (`sdl2 0.37` enlazado contra `libSDL2` del sistema) con ventana OpenGL 3.3 Core, sin bordes (`.borderless()`), redimensionable (`.resizable()`) y visual opaco de 24 bits (`alpha_size = 0`).
- **Motor de video:** `libmpv` vía FFI directo en [`src/mpv_ffi.rs`](src/mpv_ffi.rs) (`vo=libmpv`, `hwdec=auto-safe`, `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME=0`).
- **Interfaz gráfica:** `egui` + `egui_glow` en [`src/ui.rs`](src/ui.rs), dibujada en el **mismo pase OpenGL** sobre el *framebuffer* principal (`fbo = 0`) antes de un único `gl_swap_window()`.
- **Miniaturas (*preview* en timeline):** Hilo en segundo plano en [`src/preview.rs`](src/preview.rs) usando `ffmpeg` con *seek* rápido por *keyframes* (`-ss` antes de `-i`), *coalescing* de peticiones y caché en RAM.

## Por qué el *resize* *frameless* es fluido y sin *ghosting*

En **GNOME/Mutter sobre X11 con NVIDIA**, las ventanas OpenGL sin bordes sufren *ghosting* (estelas del fondo o de tamaños previos) y congelamiento durante el *resize* si no sincronizan cada cuadro con el compositor. `mpc-rs` implementa el mismo protocolo que **Chrome PiP**, **GTK** y **Qt**:

1. **Protocolo EWMH `_NET_WM_SYNC_REQUEST` (`XSync` / `libXext`):**
   - Al crear la ventana, `XSyncState::setup` en [`src/main.rs`](src/main.rs) crea un contador con `XSyncCreateCounter`, lo publica en `_NET_WM_SYNC_REQUEST_COUNTER` y añade `_NET_WM_SYNC_REQUEST` a `WM_PROTOCOLS`.
   - Un `SDL_AddEventWatch` (`syswm_event_watch`) con `SDL_SYSWMEVENT` habilitado intercepta cada `ClientMessage(_NET_WM_SYNC_REQUEST)` de Mutter y despierta el bucle de render al instante.
   - Inmediatamente después de `window.gl_swap_window()` + `gl.flush()`, se llama a `XSyncSetCounter` + `XFlush`, confirmando a Mutter que el nuevo tamaño ya fue renderizado y puede recomponer y limpiar el fondo sin estelas.
2. **Desactivar unredirect del compositor (`_NET_WM_BYPASS_COMPOSITOR = 2`):**
   - Evita que Mutter intente desviar la ventana OpenGL sin bordes en NVIDIA durante el arrastre.
3. **Visual opaco 24-bit (`alpha_size = 0`):**
   - Evita artefactos de composición ARGB de 32 bits en GLX/NVIDIA.
4. **Restricción nativa de proporción (`WM_NORMAL_HINTS` `PAspect`):**
   - En lugar de pelear con el gestor de ventanas llamando a `set_size` durante el *resize*, `set_x11_aspect_hint` configura `min_aspect` y `max_aspect` en X11 para que Mutter mantenga el *aspect ratio* nativamente (y se desactiva al instante al pasar a modo libre).
5. **HitTest nativo (`SDL_SetWindowHitTest`):**
   - Declara los bordes y esquinas de 10 px como zonas nativas de *resize* para que Mutter gestione el arrastre coordinado con `XSync`.
