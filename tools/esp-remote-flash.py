#!/usr/bin/env python3
"""Copy ESP8266 flash images to a remote Linux host and run esptool there.

Typical use:
  # once on the laptop (prol), with the ESP connected:
  python3 esp-remote-flash.py agent --listen 0.0.0.0:7878

  # on the build machine:
  python3 tools/esp-remote-flash.py flash --host prol:7878

The agent accepts one job per connection, validates hashes and protected
flash sectors, runs esptool with DIO/40 MHz/4MB-c1, and streams output back.
"""

import argparse
import hashlib
import hmac
import json
import os
import re
import shlex
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

DEFAULT_TOKEN = "esp-flash"
DEFAULT_BAUD = "460800"
FLASH_SIZE = 0x400000
PROTECTED = [
    (0x3F8000, 0x3FA000, "config store"),
    (0x3FB000, 0x3FC000, "RF calibration"),
]

MSG_AUTH = 1
MSG_MANIFEST = 2
MSG_IMAGE = 3
MSG_RUN = 4
MSG_STDOUT = 5
MSG_STDERR = 6
MSG_EXIT = 7
MSG_ERROR = 8
HEADER = struct.Struct("!BI")


def fail(msg, code=2):
    print(msg, file=sys.stderr)
    raise SystemExit(code)


def read_exact(sock, n):
    chunks = []
    left = n
    while left:
        chunk = sock.recv(left)
        if not chunk:
            raise ConnectionError("connection closed")
        chunks.append(chunk)
        left -= len(chunk)
    return b"".join(chunks)


def send_frame(sock, kind, payload=b""):
    sock.sendall(HEADER.pack(kind, len(payload)) + payload)


def recv_frame(sock):
    hdr = read_exact(sock, HEADER.size)
    kind, length = HEADER.unpack(hdr)
    payload = read_exact(sock, length) if length else b""
    return kind, payload


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def validate_images(images):
    """images: list of dicts with offset, path, size (and optional name)."""
    ranges = []
    for i, item in enumerate(images):
        offset = item["offset"]
        size = item["size"]
        if offset < 0 or size <= 0:
            raise ValueError(f"invalid image size/offset for {item.get('path', i)}")
        end = offset + size
        if end > FLASH_SIZE:
            raise ValueError(
                f"{item.get('name', item.get('path'))} exceeds 4 MB flash ({hex(end)})"
            )
        for start, stop, label in PROTECTED:
            if offset < stop and end > start:
                raise ValueError(
                    f"{item.get('name', item.get('path'))} overlaps protected {label} "
                    f"({hex(start)}..{hex(stop)})"
                )
        for (a, b, name) in ranges:
            if offset < b and end > a:
                raise ValueError(
                    f"images overlap: {name} and {item.get('name', item.get('path'))}"
                )
        ranges.append((offset, end, item.get("name", str(i))))


def detect_serial_port():
    candidates = []
    for pattern in ("/dev/ttyUSB*", "/dev/ttyACM*"):
        candidates.extend(Path("/").glob(pattern.lstrip("/")))
    by_id = Path("/dev/serial/by-id")
    if by_id.is_dir():
        candidates.extend(sorted(by_id.glob("*")))
    seen = []
    for path in candidates:
        try:
            real = str(path.resolve())
        except OSError:
            real = str(path)
        if real not in seen and Path(real).exists():
            seen.append(real)
    if len(seen) == 1:
        return seen[0]
    if not seen:
        raise RuntimeError("no serial port found (looked for /dev/ttyUSB*, /dev/ttyACM*, /dev/serial/by-id/*)")
    raise RuntimeError("multiple serial ports found: " + ", ".join(seen) + "; pass --port")


def find_esptool(explicit=None):
    if explicit:
        return shlex.split(explicit)
    for name in ("esptool", "esptool.py"):
        path = shutil.which(name)
        if path:
            return [path]
    try:
        probe = subprocess.run(
            [sys.executable, "-m", "esptool", "version"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=15,
        )
        if probe.returncode == 0:
            return [sys.executable, "-m", "esptool"]
    except Exception:
        pass
    if shutil.which("nix"):
        return ["nix", "shell", "nixpkgs#esptool", "-c", "esptool"]
    raise RuntimeError(
        "esptool not found on this host; install esptool/esptool.py, or pass --esptool"
    )


def esptool_major(esptool_cmd):
    try:
        out = subprocess.run(
            esptool_cmd + ["version"],
            capture_output=True,
            text=True,
            timeout=30,
        )
        text = out.stdout + out.stderr
        m = re.search(r"v(\d+)\.", text)
        if m:
            return int(m.group(1))
    except Exception:
        pass
    return 5


def build_esptool_command(esptool_cmd, port, baud, images, major=None):
    if major is None:
        major = esptool_major(esptool_cmd)
    write_cmd = "write-flash" if major >= 5 else "write_flash"
    mode = "flash-mode" if major >= 5 else "flash_mode"
    freq = "flash-freq" if major >= 5 else "flash_freq"
    size = "flash-size" if major >= 5 else "flash_size"
    cmd = esptool_cmd + [
        "--chip", "esp8266",
        "--port", port,
        "--baud", str(baud),
        write_cmd,
        f"--{mode}", "dio",
        f"--{freq}", "40m",
        f"--{size}", "4MB-c1",
    ]
    for offset, path in images:
        cmd.extend([hex(offset), path])
    return cmd


def handle_agent_client(conn, args, token):
    temp_dir = None
    try:
        kind, payload = recv_frame(conn)
        if kind != MSG_AUTH:
            send_frame(conn, MSG_ERROR, b"expected auth frame")
            send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
            return
        if token and not hmac.compare_digest(payload.decode("utf-8", "replace"), token):
            send_frame(conn, MSG_ERROR, b"bad token")
            send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
            return

        kind, payload = recv_frame(conn)
        if kind != MSG_MANIFEST:
            send_frame(conn, MSG_ERROR, b"expected manifest frame")
            send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
            return
        manifest = json.loads(payload.decode("utf-8"))
        images_meta = manifest.get("images", [])
        port = manifest.get("port") or None
        baud = str(manifest.get("baud", DEFAULT_BAUD))
        dry_run = bool(manifest.get("dry_run", False))

        temp_dir = tempfile.mkdtemp(prefix="esp-flash-")
        received = []
        for idx, meta in enumerate(images_meta):
            kind, payload = recv_frame(conn)
            if kind != MSG_IMAGE:
                send_frame(conn, MSG_ERROR, b"expected image frame")
                send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
                return
            if len(payload) < 4:
                send_frame(conn, MSG_ERROR, b"short image frame")
                send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
                return
            idx_recv = struct.unpack("!I", payload[:4])[0]
            data = payload[4:]
            if idx_recv != idx:
                send_frame(conn, MSG_ERROR, b"image index mismatch")
                send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
                return
            if len(data) != meta.get("size"):
                send_frame(conn, MSG_ERROR, b"image size mismatch")
                send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
                return
            digest = hashlib.sha256(data).hexdigest()
            if digest != meta.get("sha256"):
                send_frame(conn, MSG_ERROR, b"image sha256 mismatch")
                send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
                return
            name = f"image-{idx}.bin"
            path = os.path.join(temp_dir, name)
            with open(path, "wb") as f:
                f.write(data)
            received.append((int(str(meta["offset"]), 0), path))

        kind, _ = recv_frame(conn)
        if kind != MSG_RUN:
            send_frame(conn, MSG_ERROR, b"expected run frame")
            send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
            return

        # Re-validate on the agent side.
        validate_list = []
        for (offset, path), meta in zip(received, images_meta):
            validate_list.append(
                {
                    "offset": offset,
                    "size": os.path.getsize(path),
                    "path": path,
                    "name": meta.get("name", os.path.basename(path)),
                }
            )
        validate_images(validate_list)

        if port is None and not dry_run:
            port = detect_serial_port()
        if port is None:
            port = "/dev/ttyUSB0"

        esptool_cmd = find_esptool(args.esptool)
        major = esptool_major(esptool_cmd)
        cmd = build_esptool_command(esptool_cmd, port, baud, received, major=major)
        send_frame(conn, MSG_STDOUT, ("$ " + " ".join(shlex.quote(c) for c in cmd) + "\n").encode())

        if dry_run:
            send_frame(conn, MSG_EXIT, struct.pack("!i", 0))
            return

        env = dict(os.environ)
        env["PYTHONUNBUFFERED"] = "1"
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            bufsize=0,
        )
        send_lock = threading.Lock()

        def pump(stream, msg_type):
            try:
                while True:
                    chunk = stream.read(4096)
                    if not chunk:
                        break
                    with send_lock:
                        send_frame(conn, msg_type, chunk)
            except Exception:
                pass
            finally:
                try:
                    stream.close()
                except Exception:
                    pass

        t_out = threading.Thread(target=pump, args=(proc.stdout, MSG_STDOUT), daemon=True)
        t_err = threading.Thread(target=pump, args=(proc.stderr, MSG_STDERR), daemon=True)
        t_out.start()
        t_err.start()
        rc = proc.wait()
        t_out.join(timeout=5)
        t_err.join(timeout=5)
        send_frame(conn, MSG_EXIT, struct.pack("!i", rc))
    except Exception as exc:
        try:
            send_frame(conn, MSG_ERROR, str(exc).encode("utf-8", "replace"))
            send_frame(conn, MSG_EXIT, struct.pack("!i", 2))
        except Exception:
            pass
    finally:
        if temp_dir:
            shutil.rmtree(temp_dir, ignore_errors=True)


def agent_serve(args):
    token = args.token if args.token is not None else os.environ.get("ESP_FLASH_TOKEN", DEFAULT_TOKEN)
    host, _, port_text = args.listen.rpartition(":")
    if not host:
        host = "0.0.0.0"
    port = int(port_text or "7878")
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind((host, port))
    srv.listen(1)
    print(f"esp-remote-flash agent listening on {host}:{srv.getsockname()[1]}", flush=True)
    try:
        while True:
            conn, addr = srv.accept()
            print(f"connection from {addr[0]}:{addr[1]}", flush=True)
            with conn:
                conn.settimeout(None)
                handle_agent_client(conn, args, token)
            if args.once:
                break
    except KeyboardInterrupt:
        pass
    finally:
        srv.close()


def resolve_default_images(args):
    """Return list of (offset, Path) based on --image/--full/default."""
    script_dir = Path(__file__).resolve().parent
    if args.image:
        specs = args.image
        out = []
        for spec in specs:
            if ":" not in spec:
                raise ValueError(f"--image expects OFFSET:PATH, got {spec!r}")
            off_text, path_text = spec.split(":", 1)
            out.append((int(off_text, 0), Path(path_text)))
        return out

    app_path = Path(args.app) if args.app else Path("/tmp/esp-build/app-v2.bin")
    if not args.full:
        return [(0x1000, app_path)]

    sdk_text = args.sdk or os.environ.get("ESP8266_NONOS_SDK_DIR") or str(script_dir.parent.parent / "esp8266-nonos-sdk")
    sdk = Path(sdk_text)
    return [
        (0x000000, sdk / "bin" / "boot_v1.7.bin"),
        (0x001000, app_path),
        (0x3FC000, sdk / "bin" / "esp_init_data_default_v08.bin"),
        (0x3FE000, sdk / "bin" / "blank.bin"),
        (0x3FF000, sdk / "bin" / "blank.bin"),
    ]


def flash_client(args):
    token = args.token if args.token is not None else os.environ.get("ESP_FLASH_TOKEN", DEFAULT_TOKEN)
    target = args.host
    if ":" not in target:
        target = target + ":7878"
    host, _, port_text = target.rpartition(":")
    port = int(port_text)

    try:
        image_specs = resolve_default_images(args)
    except Exception as exc:
        fail(f"error: {exc}", 2)

    images = []
    for offset, path in image_specs:
        if not path.is_file():
            fail(f"error: image not found: {path}", 2)
        images.append(
            {
                "offset": offset,
                "path": str(path),
                "name": path.name,
                "size": path.stat().st_size,
            }
        )
    try:
        validate_images(images)
    except Exception as exc:
        fail(f"error: {exc}", 2)
    for item in images:
        item["sha256"] = sha256_file(item["path"])

    manifest = {
        "port": args.port,
        "baud": args.baud,
        "dry_run": bool(args.dry_run),
        "images": [
            {
                "offset": item["offset"],
                "name": item["name"],
                "size": item["size"],
                "sha256": item["sha256"],
            }
            for item in images
        ],
    }

    try:
        conn = socket.create_connection((host, port), timeout=10)
    except Exception as exc:
        fail(f"error: cannot connect to {host}:{port}: {exc}", 125)
    conn.settimeout(None)
    exit_code = 125
    try:
        with conn:
            send_frame(conn, MSG_AUTH, token.encode("utf-8"))
            send_frame(conn, MSG_MANIFEST, json.dumps(manifest).encode("utf-8"))
            for idx, item in enumerate(images):
                data = Path(item["path"]).read_bytes()
                send_frame(conn, MSG_IMAGE, struct.pack("!I", idx) + data)
            send_frame(conn, MSG_RUN)

            while True:
                kind, payload = recv_frame(conn)
                if kind == MSG_STDOUT:
                    sys.stdout.write(payload.decode("utf-8", "replace"))
                    sys.stdout.flush()
                elif kind == MSG_STDERR:
                    sys.stderr.write(payload.decode("utf-8", "replace"))
                    sys.stderr.flush()
                elif kind == MSG_ERROR:
                    sys.stderr.write("agent error: " + payload.decode("utf-8", "replace") + "\n")
                elif kind == MSG_EXIT:
                    exit_code = struct.unpack("!i", payload)[0]
                    break
    except Exception as exc:
        fail(f"error: flash transport failed: {exc}", 125)
    raise SystemExit(exit_code)


def build_parser():
    parser = argparse.ArgumentParser(description="Remote ESP8266 flasher over Tailscale/LAN")
    sub = parser.add_subparsers(dest="mode", required=True)

    ag = sub.add_parser("agent", help="run on the laptop connected to the ESP")
    ag.add_argument("--listen", default="0.0.0.0:7878", help="listen address (default 0.0.0.0:7878)")
    ag.add_argument("--token", default=None, help="shared token (default env ESP_FLASH_TOKEN or 'esp-flash')")
    ag.add_argument("--esptool", default=None, help="custom esptool command line, e.g. 'esptool.py' or 'nix shell nixpkgs#esptool -c esptool'")
    ag.add_argument("--once", action="store_true", help="handle one connection then exit")
    ag.set_defaults(func=agent_serve)

    fl = sub.add_parser("flash", help="run on the build machine to send and flash images")
    fl.add_argument("--host", default="prol:7878", help="agent host:port (default prol:7878)")
    fl.add_argument("--token", default=None, help="shared token (default env ESP_FLASH_TOKEN or 'esp-flash')")
    fl.add_argument("--port", default=None, help="serial port on the agent, e.g. /dev/ttyUSB0 (default auto-detect)")
    fl.add_argument("--baud", default=DEFAULT_BAUD, help=f"esptool baud (default {DEFAULT_BAUD})")
    fl.add_argument("--full", action="store_true", help="write bootloader, init data, and blank sectors too")
    fl.add_argument("--app", default=None, help="app image path (default /tmp/esp-build/app-v2.bin)")
    fl.add_argument("--sdk", default=None, help="NONOS SDK root for --full (default env ESP8266_NONOS_SDK_DIR)")
    fl.add_argument("--image", action="append", default=None, metavar="OFFSET:PATH", help="explicit offset:path image (repeatable; overrides defaults)")
    fl.add_argument("--dry-run", action="store_true", help="validate and print the esptool command without flashing")
    fl.set_defaults(func=flash_client)
    return parser


def main():
    parser = build_parser()
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
