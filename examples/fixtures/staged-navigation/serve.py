"""Serve the built fixture and hold its delivery image until Return is pressed."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Event, Thread
from urllib.parse import urlsplit
import argparse


FIXTURE = Path(__file__).resolve().parent


class Handler(SimpleHTTPRequestHandler):
    def translate_path(self, path):
        # The CLI serves public files directly from the project during hot reload.
        if urlsplit(path).path == "/navigation.html":
            return str(FIXTURE / "public/navigation.html")
        return super().translate_path(path)

    def do_GET(self):
        if urlsplit(self.path).path == "/assets/delivery.png":
            print("Delivery image requested.", flush=True)
            self.server.delivery.wait()
        super().do_GET()

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=49583)
    args = parser.parse_args()
    root = FIXTURE / ".pax/build/debug/web"
    if not (root / "pax-cartridge.js").is_file():
        parser.error("Build the web fixture before starting this server.")
    with ThreadingHTTPServer(("127.0.0.1", args.port), partial(Handler, directory=root)) as server:
        server.delivery = Event()
        Thread(target=server.serve_forever, daemon=True).start()
        print(f"http://127.0.0.1:{args.port}/navigation.html?pax_renderer=gpu", flush=True)
        try:
            while True:
                input("Press Return to release Delivery. ")
                server.delivery.set()
                input("Press Return to hold Delivery for the next reload. ")
                server.delivery = Event()
        except (EOFError, KeyboardInterrupt):
            pass
        finally:
            server.delivery.set()
            server.shutdown()
