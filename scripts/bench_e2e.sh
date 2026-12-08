#!/usr/bin/env bash
set -euo pipefail

BIN="${1:-./target/release/mpc-rs}"
VIDEO="${2:-}"
RUNS="${3:-3}"

if [[ ! -x "$BIN" ]]; then
  echo "Error: binary not executable: $BIN" >&2
  exit 1
fi

if [[ -z "${DISPLAY:-}" ]]; then
  echo "Error: DISPLAY not set (E2E X11 benchmark requires an active X11 display)." >&2
  exit 1
fi

now_ms() {
  date +%s%3N
}

find_window_for_pid() {
  local target_pid="$1"
  local ids
  ids=$(xprop -root _NET_CLIENT_LIST 2>/dev/null | sed 's/.*# //; s/,//g')
  for wid in $ids; do
    local wpid
    wpid=$(xprop -id "$wid" _NET_WM_PID 2>/dev/null | awk '{print $NF}')
    if [[ "$wpid" == "$target_pid" ]]; then
      echo "$wid"
      return 0
    fi
  done
  return 1
}

echo "=== MPC-RS Real E2E X11 Benchmark ($RUNS runs) ==="
echo "Binary: $BIN"
echo "Media : ${VIDEO:-<empty window>}"
echo ""
printf "| %-6s | %-18s | %-16s | %-12s |\n" "Run" "Startup -> Map" "Clean Close" "RSS Memory"
printf "|--------|--------------------|------------------|--------------|\n"

total_open=0
total_close=0
total_rss=0

for i in $(seq 1 "$RUNS"); do
  t_start=$(now_ms)
  if [[ -n "$VIDEO" ]]; then
    "$BIN" "$VIDEO" >/dev/null 2>&1 &
  else
    "$BIN" >/dev/null 2>&1 &
  fi
  pid=$!

  wid=""
  for _ in $(seq 1 400); do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "Process exited prematurely on run $i" >&2
      exit 1
    fi
    if wid=$(find_window_for_pid "$pid"); then
      break
    fi
    sleep 0.01
  done
  t_mapped=$(now_ms)
  open_ms=$((t_mapped - t_start))

  # Let mpv load first frame & measure RSS
  sleep 0.35
  rss_kb=$(ps -o rss= -p "$pid" 2>/dev/null | tr -d ' ' || echo 0)
  rss_mb=$(awk "BEGIN { printf \"%.1f\", ${rss_kb:-0} / 1024 }")

  # Send clean close (SIGTERM -> SDL_Quit) and measure exit latency
  t_close_start=$(now_ms)
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  t_closed=$(now_ms)
  close_ms=$((t_closed - t_close_start))

  printf "| %-6s | %15d ms | %13d ms | %9s MB |\n" "#$i" "$open_ms" "$close_ms" "$rss_mb"
  total_open=$((total_open + open_ms))
  total_close=$((total_close + close_ms))
  total_rss=$((total_rss + rss_kb))
  sleep 0.15
done

avg_open=$((total_open / RUNS))
avg_close=$((total_close / RUNS))
avg_rss=$(awk "BEGIN { printf \"%.1f\", ($total_rss / $RUNS) / 1024 }")
echo ""
echo "Average Startup -> Window Mapped : ${avg_open} ms"
echo "Average Clean Close              : ${avg_close} ms"
echo "Average RSS Memory               : ${avg_rss} MB"
