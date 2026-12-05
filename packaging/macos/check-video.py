#!/usr/bin/env python3
"""Play a solid magenta clip in a real mpv window and check that what mpv
renders is magenta. Fails if mpv crashes, stalls or draws something else.

    check-video.py <mpv> <mpv config folder> <output folder>
"""
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib

WIDTH, HEIGHT = 640, 360


def write_clip(path):
    """Four seconds of magenta as raw YUV4MPEG2 (needs no encoder)."""
    pixels = WIDTH * HEIGHT
    frame = b"FRAME\n" + bytes([105]) * pixels + bytes([212]) * (pixels // 4) + bytes([234]) * (pixels // 4)
    with open(path, "wb") as out:
        out.write(b"YUV4MPEG2 W%d H%d F25:1 Ip A1:1 C420jpeg\n" % (WIDTH, HEIGHT))
        for _ in range(100):
            out.write(frame)


def centre_pixel(path):
    """RGB (0-255) of the middle pixel of a non-interlaced 8/16-bit PNG."""
    with open(path, "rb") as handle:
        data = handle.read()
    position, packed = 8, b""
    while position < len(data):
        length, kind = struct.unpack(">I4s", data[position : position + 8])
        body = data[position + 8 : position + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            packed += body
        position += 12 + length
    if colour not in (2, 6) or depth not in (8, 16) or interlace:
        raise ValueError(f"unexpected PNG: depth {depth}, colour type {colour}")
    step = (3 if colour == 2 else 4) * depth // 8
    stride = width * step
    raw = zlib.decompress(packed)
    previous = bytearray(stride)
    for y in range(height // 2 + 1):
        method = raw[y * (stride + 1)]
        row = bytearray(raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)])
        for i in range(stride):
            left = row[i - step] if i >= step else 0
            up = previous[i]
            corner = previous[i - step] if i >= step else 0
            if method == 1:
                row[i] = (row[i] + left) & 255
            elif method == 2:
                row[i] = (row[i] + up) & 255
            elif method == 3:
                row[i] = (row[i] + (left + up) // 2) & 255
            elif method == 4:
                estimate = left + up - corner
                nearest = min((left, up, corner), key=lambda v: abs(estimate - v))
                row[i] = (row[i] + nearest) & 255
        previous = row
    start = (width // 2) * step
    return tuple(previous[start + channel * depth // 8] for channel in range(3))


def play(mpv, config, out):
    work = tempfile.mkdtemp()
    clip, shot = os.path.join(work, "magenta.y4m"), os.path.abspath(os.path.join(out, "video-window.png"))
    write_clip(clip)
    sock = f"/tmp/jr-video-{os.getpid()}.sock"
    process = subprocess.Popen(
        [mpv, f"--config-dir={config}", f"--gpu-shader-cache-dir={work}/shaders", f"--watch-later-dir={work}/later",
         "--idle=yes", "--force-window=yes", "--keep-open=no", f"--input-ipc-server={sock}",
         f"--log-file={out}/video.log"],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    try:
        client = socket.socket(socket.AF_UNIX)
        deadline = time.time() + 60
        while True:
            try:
                client.connect(sock)
                break
            except OSError:
                if time.time() > deadline or process.poll() is not None:
                    sys.exit(f"mpv IPC socket did not appear (exit code {process.poll()})")
                time.sleep(0.1)
        client.settimeout(0.2)

        def send(*command, request=0):
            client.sendall((json.dumps({"command": command, "request_id": request}) + "\n").encode())

        send("observe_property", 1, "time-pos")
        send("loadfile", clip)
        buffer, asked = b"", False
        while time.time() < deadline:
            try:
                chunk = client.recv(65536)
                if not chunk:
                    break
                buffer += chunk
            except socket.timeout:
                continue
            *lines, buffer = buffer.split(b"\n")
            for line in lines:
                message = json.loads(line)
                if message.get("name") == "time-pos" and (message.get("data") or 0) > 1 and not asked:
                    asked = True
                    send("screenshot-to-file", shot, "window", request=2)
                elif message.get("request_id") == 2 and message.get("error") != "success":
                    sys.exit(f"screenshot failed: {message}")
                elif message.get("event") == "end-file":
                    if message.get("reason") != "eof" or not asked:
                        sys.exit(f"playback ended early: {message}")
                    red, green, blue = centre_pixel(shot)
                    print(f"played to the end; centre of the rendered window is rgb({red}, {green}, {blue})")
                    if not (red > 200 and green < 60 and blue > 200):
                        sys.exit("that is not the magenta clip")
                    return
        time.sleep(1)
        sys.exit(f"playback did not finish (mpv exit code {process.poll()})")
    finally:
        process.kill()
        process.wait()


if __name__ == "__main__":
    play(*sys.argv[1:])
