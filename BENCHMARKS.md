# MPC-RS — Tests y Benchmarks de Rendimiento

Este documento recoge la suite de pruebas unitarias/integración y los *benchmarks* reales medidos sobre **`mpc-rs`** (`--release`, LTO `thin`, `opt-level = 3`), junto con las oportunidades concretas de optimización detectadas a partir de los datos.

## Cómo ejecutar

### Unit tests e integración de UI (headless, sin X11)
```bash
cargo test
```
Incluye **12 tests**:
- **9 unit tests** en [`src/layout.rs`](src/layout.rs): agrupación progresiva de controles (`compute_bar_layout`), tamaño inicial `600×600` (horizontal, vertical, cuadrado, inválidos), dimensiones pares y proporción de miniaturas (`compute_preview_dimensions`), formato de tiempo (`format_time`), filtros de extensiones multimedia (`is_media_ext`) y detección de los 8 bordes/esquinas (`detect_edge_zone`).
- **3 tests de integración UI** en [`tests/ui_tests.rs`](tests/ui_tests.rs): renderizado completo y teselación `egui` en anchos amplios y estrechos (con menú `⋯` abierto), scroll del mouse sobre el timeline emitiendo `seek_relative`, y curva *alpha* del OSD.

### Suite de Benchmarks
```bash
cargo run --release --bin mpc-bench -- /ruta/al/video.mp4
```

---

## Resultados Medidos (Linux x86_64 · Zorin OS 18.2 · NVIDIA RTX 3060)

Presupuesto por cuadro de referencia:
- **60 FPS:** `16,667 µs` (`16.67 ms`)
- **144 FPS:** `6,944 µs` (`6.94 ms`)

| Benchmark | Iteraciones | Media | p50 | p95 | p99 | % del presupuesto 60 FPS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `layout::compute_bar_layout` | 10,000 | `0.03 µs` | `0.02 µs` | `0.04 µs` | `0.04 µs` | `0.0001%` |
| `layout::format_time + aspect math` | 10,000 | `0.09 µs` | `0.08 µs` | `0.14 µs` | `0.16 µs` | `0.0005%` |
| `ui::draw_hud + tessellate (1280×720 full)` | 500 | `23.45 µs` | `22.27 µs` | `32.43 µs` | `34.09 µs` | `0.13%` |
| `ui::draw_hud + tessellate (338×600 + popup)` | 500 | `21.13 µs` | `20.77 µs` | `23.97 µs` | `27.28 µs` | `0.12%` |
| `ui::draw_hud + tessellate (200-item list)` | 300 | `119.04 µs` | `102.92 µs` | `161.22 µs` | `167.97 µs` | `0.62%` |
| `fs::scan_folder_playlist (real dir)` | 100 | `67.47 µs` | `68.69 µs` | `79.61 µs` | `81.58 µs` | *(solo al abrir)* |
| `preview::decode_preview_frame (ffmpeg cold)` | 8 | `70,743.75 µs` | `71,560.46 µs` | `85,330.07 µs` | `85,330.07 µs` | *(hilo secundario)* |

---

## Análisis y Oportunidades de Mejora Detectadas

1. **Decodificación de miniaturas en frío (`~71.5 ms` p50 — Mayor oportunidad de mejora):**
   - Aunque corre en un hilo secundario (nunca bloquea el render principal), lanzar un subproceso nuevo de `ffmpeg` por cada *bucket* no cacheado paga el costo de `fork/exec` + apertura del contenedor + inicialización del decodificador en cada cuadro.
   - **Mejora propuesta:** mantener un decodificador persistente (`ffmpeg-next` / `libavformat`+`libavcodec` en el hilo *worker*) que reutilice el demuxer abierto y haga `av_seek_frame` en memoria → reduciría la latencia en frío de **~71 ms a ~3–8 ms** (10×–20× más rápido).
   - **Mejora complementaria:** pre-generar en segundo plano una tira inicial de ~12 miniaturas clave al abrir el video para que el *scrubbing* sea `0 ms` instantáneo desde el primer segundo.

2. **Lista de reproducción grande (`102.9 µs` con 200 elementos vs `22.3 µs` normal):**
   - Actualmente el `ScrollArea` de la lista itera sobre todos los elementos del `Vec<String>` en cada frame cuando el panel está abierto.
   - **Mejora propuesta:** usar `ScrollArea::show_rows(...)` (virtualización de filas en `egui`) para renderizar únicamente las ~12 filas visibles en pantalla, manteniendo el costo en `~25 µs` incluso con carpetas de 10,000 videos.

3. **Escaneo de carpetas (`68.7 µs`):**
   - Actualmente corre síncrono al abrir un archivo; para carpetas locales es imperceptible (`< 0.1 ms`), pero en discos de red (SMB/NFS) o carpetas con miles de archivos podría añadir latencia de apertura.
   - **Mejora propuesta:** mover `scan_folder_playlist` a un hilo en segundo plano y actualizar `state.playlist` por canal sin bloquear la carga del video.

4. **HUD y Layout (`22.3 µs` por frame):**
   - La interfaz *Liquid Glass* + teselación consume apenas **0.13% del presupuesto de 60 FPS** (y **0.32% a 144 FPS**). No representa ningún cuello de botella.
