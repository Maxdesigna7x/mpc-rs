#!/usr/bin/env python3
"""
Real X11 E2E test for MPC-RS:
1. Launches mpc-rs with a real video file.
2. Drags the window via XTest mouse events and verifies it moved.
3. Immediately performs ONE single click and asserts TOGGLE_PAUSE fires on the VERY FIRST click.
4. Drags the window to the screen edge, verifies no freeze, and asserts ONE single click fires TOGGLE_PAUSE again.
"""

import os
import signal
import subprocess
import sys
import time
from Xlib import X, display
from Xlib.ext import xtest


def find_window_by_pid(d, pid, timeout=5.0):
    root = d.screen().root
    net_client_list = d.intern_atom("_NET_CLIENT_LIST")
    net_wm_pid = d.intern_atom("_NET_WM_PID")
    deadline = time.time() + timeout
    while time.time() < deadline:
        prop = root.get_full_property(net_client_list, X.AnyPropertyType)
        if prop:
            for wid in prop.value:
                win = d.create_resource_object("window", wid)
                try:
                    p = win.get_full_property(net_wm_pid, X.AnyPropertyType)
                    if p and p.value and p.value[0] == pid:
                        return win
                except Exception:
                    pass
        time.sleep(0.05)
    return None


def get_abs_geometry(d, win):
    root = d.screen().root
    geom = win.get_geometry()
    coords = win.translate_coords(root, 0, 0)
    # translate_coords returns coords of root relative to win -> negate for win relative to root
    return (-coords.x, -coords.y, geom.width, geom.height)


def move_mouse(d, x, y):
    xtest.fake_input(d, X.MotionNotify, x=int(x), y=int(y))
    d.sync()


def drag_mouse(d, x0, y0, x1, y1, steps=12):
    move_mouse(d, x0, y0)
    time.sleep(0.05)
    xtest.fake_input(d, X.ButtonPress, 1)
    d.sync()
    time.sleep(0.04)
    for i in range(1, steps + 1):
        nx = x0 + (x1 - x0) * i / steps
        ny = y0 + (y1 - y0) * i / steps
        move_mouse(d, nx, ny)
        time.sleep(0.015)
    time.sleep(0.04)
    xtest.fake_input(d, X.ButtonRelease, 1)
    d.sync()


def single_click(d, x, y):
    move_mouse(d, x, y)
    time.sleep(0.04)
    xtest.fake_input(d, X.ButtonPress, 1)
    d.sync()
    time.sleep(0.03)
    xtest.fake_input(d, X.ButtonRelease, 1)
    d.sync()


def main():
    binary = sys.argv[1] if len(sys.argv) > 1 else "./target/release/mpc-rs"
    video = sys.argv[2] if len(sys.argv) > 2 else "/home/randy/Vídeos/Video by merymercy-DQnHlxXD82d.mp4"

    env = os.environ.copy()
    env["MPC_DEBUG_EVENTS"] = "1"
    proc = subprocess.Popen(
        [binary, video],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
    )

    d = display.Display()
    try:
        win = find_window_by_pid(d, proc.pid, timeout=5.0)
        assert win is not None, "Window never mapped!"
        time.sleep(0.5)  # let video load & aspect-snap

        x0, y0, w0, h0 = get_abs_geometry(d, win)
        cx, cy = x0 + w0 // 2, y0 + h0 // 2
        print(f"Initial window rect: ({x0}, {y0}, {w0}x{h0}), center=({cx},{cy})")

        # Test 1: Drag window +120px right, +50px down
        drag_mouse(d, cx, cy, cx + 120, cy + 50)
        time.sleep(0.25)
        x1, y1, w1, h1 = get_abs_geometry(d, win)
        print(f"After drag 1 rect:   ({x1}, {y1}, {w1}x{h1})")
        assert abs(x1 - x0) > 40 or abs(y1 - y0) > 20, f"Window did not move! ({x0},{y0}) -> ({x1},{y1})"

        # Test 1b: ONE SINGLE CLICK immediately after drag -> MUST toggle pause on 1st click!
        single_click(d, x1 + w1 // 2, y1 + h1 // 2)
        time.sleep(0.30)

        # Test 2: Drag window to left screen edge (x=15) -> MUST NOT freeze OS & 1st click must work!
        cx2, cy2 = x1 + w1 // 2, y1 + h1 // 2
        drag_mouse(d, cx2, cy2, 20, cy2)
        time.sleep(0.25)
        x2, y2, w2, h2 = get_abs_geometry(d, win)
        print(f"After edge drag rect: ({x2}, {y2}, {w2}x{h2})")

        single_click(d, x2 + w2 // 2, y2 + h2 // 2)
        time.sleep(0.30)

        # Clean shutdown
        proc.send_signal(signal.SIGTERM)
        _, stderr_out = proc.communicate(timeout=3.0)
        print("=== MPC_E2E LOG ===")
        print(stderr_out.strip())

        toggles = [line for line in stderr_out.splitlines() if "[MPC_E2E] TOGGLE_PAUSE" in line]
        print(f"\nDetected TOGGLE_PAUSE count: {len(toggles)} (expected 2)")
        if len(toggles) != 2:
            print("FAIL: First click after drag was swallowed!")
            sys.exit(1)
        print("PASS: Both drags worked without freezing AND the very first click after each drag toggled pause!")
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                _, err = proc.communicate(timeout=2.0)
                if err:
                    print("=== MPC_E2E LOG (on exit) ===")
                    print(err.strip())
            except Exception:
                proc.kill()


if __name__ == "__main__":
    main()
