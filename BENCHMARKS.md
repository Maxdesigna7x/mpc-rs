# MPC-RS — Tests, Benchmarks y Optimizaciones

Este documento registra la suite de pruebas (unitarias, integración UI headless y E2E reales en X11) y los resultados **Antes vs. Después** de implementar las optimizaciones de arquitectura en `mpc-rs`.

## Cómo ejecutar la suite completa

```bash
# 1. Tests unitarios (11) + integración UI headless (6)
cargo test

# 2. Benchmarks micro + UI + ffmpeg (modo release)
cargo build --release --bin mpc-rs --bin mpc-bench
./target/release/mpc-bench "/ruta/a/tu/video.mp4"

# 3. Benchmark E2E real en X11 (apertura -> ventana mapeada, cierre limpio, RAM)
bash scripts/bench_e2e.sh ./target/release/mpc-rs "/ruta/a/tu/video.mp4" 3
```

---

## Cobertura de Tests (`cargo test` — 17/17 passing)

### Unit tests ([`src/layout.rs`](src/layout.rs)) — 11 tests
- Cálculo inicial de ventana respetando aspect ratio dentro de `600×600` (landscape 16:9, vertical 9:16, cuadrado, ultrawide 21:9, tall 1:4 e inválidos).
- Dimensiones de miniatura de preview (respeta aspect ratio y garantiza ancho/alto par para `ffmpeg` + OpenGL).
- Layout progresivo de barra inferior (`compute_bar_layout`): todos visibles vs. colapso gradual hacia el menú `⋯`.
- Formateo de tiempos (`MM:SS` y `H:MM:SS`).
- Detección de extensiones multimedia (`is_image_ext`, `is_video_or_audio_ext`, `is_media_ext`).
- Detección de zonas de borde/esquina para resize frameless (`detect_edge_zone`).
- Normalización de rutas arrastradas (`normalize_drop_path`: `file://` URI, `%20`, UTF-8 percent-encoded y espacios).

### Integration UI tests headless ([`tests/ui_tests.rs`](tests/ui_tests.rs)) — 6 tests
- Renderizado limpio del HUD en anchos amplios (`1280×720`), medianos (`480×400`) y verticales estrechos (`260×600`) con menú `⋯` abierto.
- Rueda del mouse sobre el timeline emitiendo `seek_relative = Some(+5.0)`.
- Modo imagen ocultando los controles de video y bloqueando seeks por scroll.
- Virtualización de playlist con **5,000 elementos** verificando que `egui` solo construye las filas visibles (`< 400` shapes en vez de `> 10,000`).
- Estado inicial vacío sin archivo cargado.
- Ciclo de opacidad del OSD toast.

---

## Resultados: Antes vs. Después (`mpc-bench` release)

Entorno: Zorin OS 18.2 (Ubuntu 24.04 X11, GNOME/Mutter), NVIDIA RTX 3060, `rustc --release`.
Presupuesto de frame: **16,667 µs** (60 FPS) / **6,944 µs** (144 FPS).

| Benchmark | Antes (p50) | Después (p50) | Mejora |
|-----------|------------:|--------------:|--------|
| `layout::compute_bar_layout` | 0.02 µs | **0.03 µs** | ~30 ns (despreciable) |
| `layout::format_time + aspect math` | 0.09 µs | **0.09 µs** | ~90 ns |
| `layout::normalize_drop_path (file:// UTF-8)` | — | **0.10 µs** | Nuevo |
| `ui::draw_hud + tessellate (1280×720 full)` | 22.27 µs | **22.33 µs** | 0.13% del frame a 60 FPS |
| `ui::draw_hud + tessellate (338×600 + popup)` | 20.77 µs | **20.95 µs** | 0.12% del frame a 60 FPS |
| `ui::draw_hud + tessellate (image mode)` | — | **3.51 µs** | Nuevo (mínimo overhead) |
| `ui::draw_hud + tessellate (200-item list)` | 102.92 µs | **36.05 µs** | **2.85× más rápido** (`ScrollArea::show_rows`) |
| `ui::draw_hud + tessellate (5,000-item list)` | ~2,500+ µs | **35.98 µs** | **O(1) constante** (~70× más rápido) |
| `fs::scan_folder_playlist` en hilo UI | 68.69 µs (bloqueante) | **0.00 µs en UI** | Asíncrono en hilo worker (`45.13 µs` en background) |
| `preview::decode_preview_frame` (frío, 1 frame) | 71.56 ms | 67.64 ms | Fallback bajo demanda |
| `preview::decode_preview_strip` (16 frames, 1 paso) | 71.56 ms / frame | **5.34 ms / frame** (85.41 ms total) | **12.7× más rápido por miniatura** (pre-warming asíncrono) |
| `mpv::seek_absolute` (clic timeline: exact → keyframes) | 35.93 ms (p95 48.24 ms) | **23.78 ms** (p95 **25.24 ms**) | **1.51× más rápido** + sin re-seek al soltar drag |
| `mpv::seek_relative` (+5s / -5s flechas y scroll) | 28.11 ms | **26.10 ms** (`relative+keyframes`) | RAM cache + `audio-buffer=0.02` + `initial-audio-sync=no` |
| `mpv::loop_file wraparound` (EOF → 0s) | 131.15 ms | **81.63 ms** | **38% más rápido** (y mucho menos pause en PipeWire/PulseAudio) |

---

## Benchmarks E2E Reales en X11 ([`scripts/bench_e2e.sh`](scripts/bench_e2e.sh))

Medición real desde la invocación del proceso hasta que X11/Mutter mapea la ventana (`_NET_CLIENT_LIST` + `_NET_WM_PID`), más tiempo de cierre limpio (`SIGTERM` -> teardown OpenGL/libmpv/XSync -> exit 0) y memoria RSS:

| Escenario (3 corridas) | Apertura → Ventana mapeada (promedio) | Cierre limpio (promedio) | Memoria RSS (promedio) |
|------------------------|--------------------------------------:|-------------------------:|-----------------------:|
| Ventana vacía | **229 ms** (189–259 ms) | **77 ms** (76–79 ms) | 278.9 MB |
| Video real MP4 (960×720, `libmpv` GPU) | **266 ms** (228–341 ms, **228 ms** en caliente) | **104 ms** (91–121 ms) | 325.7 MB |

---

## Optimizaciones implementadas

1. **Playlist virtualizada (`ScrollArea::show_rows`)** en [`src/ui.rs`](src/ui.rs): El costo de renderizar la lista pasó de lineal $O(N)$ a constante $O(1)$ respecto al total de elementos (36 µs tanto con 200 como con 5,000 archivos).
2. **Escaneo de carpeta en hilo de fondo** en [`src/main.rs`](src/main.rs): Al abrir o arrastrar un archivo, `open_file` nunca bloquea el hilo principal esperando `std::fs::read_dir`; un hilo worker con coalescing escanea la carpeta y notifica por `SDL_PushEvent`.
3. **Pre-warming de miniaturas en 1 sola pasada de `ffmpeg`** en [`src/preview.rs`](src/preview.rs): Al cargar un video se lanza un único proceso `ffmpeg -skip_frame nokey` que extrae 16 keyframes distribuidos a lo largo del video en ~85 ms (5.34 ms/miniatura) y los inyecta en caché para hover instantáneo en la barra de progreso.
4. **Foco inmediato y click-through tras Drag & Drop** en [`src/main.rs`](src/main.rs): `SDL_MOUSE_FOCUS_CLICKTHROUGH=1` + `window.raise()` + `XSetInputFocus` garantizan que el primer clic o arrastre tras soltar un archivo nuevo funcione de inmediato sin requerir doble interacción.
5. **Clic único más ágil (`145 ms` con polling de `8 ms`)** en [`src/main.rs`](src/main.rs): Reduce la latencia de Play/Pause en un 34% manteniendo cero falsos positivos al hacer doble clic rápido para pantalla completa.
