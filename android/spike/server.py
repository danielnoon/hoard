"""Desktop test server for the spike-android-bindings slice. Standard library only.

    python3 server.py 8787 100.86.205.45 192.168.0.141

Listens on each address given. Every request is logged with the client's address, which
shows whether the phone arrived over Tailscale (100.x) or the LAN.
"""

import select
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def pattern(size):
    """The bytes the core's echo check sends: byte i is (i * 31 + 7) & 0xff."""
    return bytes(((i * 31 + 7) & 0xFF) for i in range(256)) * (size // 256 + 1)


def log(message):
    print(f"{time.strftime('%H:%M:%S')} {message}", flush=True)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        log(f"{self.client_address[0]} -> {self.server.server_address[0]} {fmt % args}")

    def plain(self, status, text, headers=()):
        body = text if isinstance(text, bytes) else text.encode()
        self.send_response(status)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)

    def gone(self):
        """True once the client has closed its end of the connection."""
        readable, _, _ = select.select([self.connection], [], [], 0)
        if not readable:
            return False
        try:
            return self.connection.recv(1, socket.MSG_PEEK) == b""
        except OSError:
            return True

    def do_GET(self):
        who = self.client_address[0]
        if self.path == "/hello":
            self.plain(200, "hello n=42 from the desktop\n")
        elif self.path == "/slow":
            started = time.monotonic()
            while time.monotonic() - started < 30:
                if self.gone():
                    log(f"{who} /slow: client disconnected after {time.monotonic() - started:.1f} s")
                    self.close_connection = True
                    return
                time.sleep(0.05)
            self.plain(200, "slow answer\n")
        elif self.path == "/events":
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            n = 0
            started = time.monotonic()
            try:
                while True:
                    stamp = int((time.monotonic() - started) * 1000)
                    self.wfile.write(f"id: {n}\ndata: tick {n} at {stamp} ms\n\n".encode())
                    self.wfile.flush()
                    n += 1
                    time.sleep(0.25)
                    if self.gone():
                        break
            except OSError:
                pass
            log(f"{who} /events: client disconnected after {n} events, {time.monotonic() - started:.1f} s")
        else:
            self.plain(404, "no such path\n")

    def do_POST(self):
        if self.path != "/echo":
            self.plain(404, "no such path\n")
            return
        length = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(length)
        intact = body == pattern(length)[:length]
        log(f"{self.client_address[0]} /echo: {length} bytes, intact={intact}")
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(length))
        self.send_header("X-Request-Intact", "1" if intact else "0")
        self.end_headers()
        self.wfile.write(body)


def main():
    port = int(sys.argv[1])
    for address in sys.argv[2:]:
        server = ThreadingHTTPServer((address, port), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        log(f"listening on http://{address}:{port}")
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
