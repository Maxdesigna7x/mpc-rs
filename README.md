# MPC-RS

Reproductor de video minimalista, ultrarrápido y acelerado por GPU para Linux, escrito desde cero en **Rust** con **SDL2**, **OpenGL 3.3**, **`libmpv`** y una interfaz flotante estilo **Liquid Glass** (`egui_glow`).

![MPC-RS Preview](assets/preview.png)

## Características principales

- **Motor gráfico en un solo pase GPU:** `libmpv` renderiza el video directamente al *framebuffer* principal y `egui_glow` dibuja la interfaz encima en el mismo `swap_buffers()` → arranque casi instantáneo y cero parpadeo negro.
- **Ventana *frameless* estilo PiP con *resize* a 60+ FPS sin *ghosting*:** implementa el protocolo X11 **`_NET_WM_SYNC_REQUEST` (`XSync`)** + `SDL_SetWindowHitTest` + `WM_NORMAL_HINTS` (`PAspect`), exactamente igual que Chrome PiP y GTK/Qt (detalles en [`ARCHITECTURE.md`](ARCHITECTURE.md)).
- **Todos los formatos y aceleración por hardware:** soporte completo vía `libmpv` (MP4, MKV, WebM, AVI, MOV, HEVC, AV1, VP9, etc.) con decodificación GPU (`hwdec=auto-safe` / NVDEC).
- **Barra *Liquid Glass* en 2 niveles:**
  - **Nivel superior:** línea de tiempo a todo lo ancho con ***preview* flotante en miniatura** al pasar el mouse (decodificado en segundo plano con caché en RAM).
  - **Nivel inferior:** Play/Pausa, tiempo, modo **Loop / Siguiente en carpeta** (Loop activado por defecto), volumen, bloqueo de *aspect ratio* (`AR` / libre), velocidad, abrir archivo, lista de reproducción y pantalla completa.
- **Controles de ventana discretos:** botones minimalistas de minimizar (`─`) y cerrar (`✕`) solo al hacer *hover*, con animación *fade-in / fade-out*.
- **OSD visual flotante:** indicadores translúcidos en tiempo real para volumen, *seek* y escala interna.

## Atajos de teclado y mouse

| Acción | Control |
| --- | --- |
| Play / Pausa | `Espacio` o **1 clic** sobre el video |
| Pantalla completa (*always-on-top*) | `F`, `Enter` o **doble clic** sobre el video (`Esc` para salir) |
| Mover ventana | **Mantener clic izquierdo y arrastrar** sobre el video |
| Redimensionar ventana | Arrastrar cualquier borde o esquina |
| Bloquear / liberar *aspect ratio* | `A` o botón de cuadrados concéntricos |
| Adelantar / retroceder | `←` / `→` (±5s) · `Shift` + `←` / `→` (±30s) |
| Volumen / Silenciar | Rueda del mouse o `↑` / `↓` · `M` para silenciar |
| Abrir archivo | `O` o arrastrar y soltar un video en la ventana |
| Lista de videos de la carpeta | `L` |
| Ocultar siempre controles / modo auto-ocultar | `1` (ocultar siempre) / `2` (auto-ocultar al salir el mouse) |
| Escala interna del video (Numpad) | `Numpad 9` / `1` (zoom parejo), `8` / `2` (alto), `6` / `4` (ancho), `5` (restablecer) |

## Instalación

### 1. Paquete `.deb` (Ubuntu / Zorin OS / Debian / Pop!_OS / Mint)
Descarga `mpc-rs_0.1.0_amd64.deb` desde la sección [**Releases**](https://github.com/Maxdesigna7x/mpc-rs/releases) e instálalo con:

```bash
sudo apt install ./mpc-rs_0.1.0_amd64.deb
```

### 2. Flatpak
Puedes compilar e instalar el paquete Flatpak usando el manifiesto incluido en [`packaging/flatpak/io.github.maxdesigna7x.mpc_rs.yml`](packaging/flatpak/io.github.maxdesigna7x.mpc_rs.yml):

```bash
flatpak-builder --user --install --force-clean build-flatpak packaging/flatpak/io.github.maxdesigna7x.mpc_rs.yml
flatpak run io.github.maxdesigna7x.mpc_rs /ruta/al/video.mp4
```

### 3. Compilar desde código fuente

```bash
sudo apt update && sudo apt install -y build-essential pkg-config libmpv-dev libsdl2-dev libx11-dev libxext-dev ffmpeg
cargo build --release
./target/release/mpc-rs /ruta/al/video.mp4
```

Para generar tu propio `.deb`:
```bash
bash packaging/build-deb.sh 0.1.0
```

## Arquitectura y Benchmarks

- [`ARCHITECTURE.md`](ARCHITECTURE.md): detalles técnicos del renderizado OpenGL en un solo pase y la sincronización X11 `_NET_WM_SYNC_REQUEST` (`XSync`) en GNOME/Mutter + NVIDIA.
- [`BENCHMARKS.md`](BENCHMARKS.md): suite de pruebas (`cargo test`), resultados medidos (`mpc-bench`) y oportunidades de optimización detectadas.
