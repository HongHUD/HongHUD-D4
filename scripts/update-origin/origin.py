"""Quota gate and single-range streaming backend, reachable only through an nginx Unix socket."""
from contextlib import closing
import datetime
import hashlib
import http.server
import os
from pathlib import Path
import re
import socketserver
import sqlite3

ROOT = Path("/var/lib/honghud-releases")
DB = Path("/var/lib/honghud-quota/usage.sqlite")
MIB = 1024**2
LIMITS = (512*MIB, 12*1024*MIB, 300*1024*MIB)


def reserve(db, client, size, limits=LIMITS):
    day = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
    keys = (("ip:"+client, day), ("daily", day), ("monthly", day[:7]))
    with closing(sqlite3.connect(db, timeout=2)) as conn, conn:
        conn.execute("BEGIN IMMEDIATE")
        conn.execute("CREATE TABLE IF NOT EXISTS usage (scope TEXT, period TEXT, n INTEGER, PRIMARY KEY(scope,period))")
        for (scope, period), limit in zip(keys, limits):
            row = conn.execute("SELECT n FROM usage WHERE scope=? AND period=?", (scope,period)).fetchone()
            if size + (row[0] if row else 0) > limit:
                conn.rollback()
                return False
            conn.execute("INSERT INTO usage VALUES(?,?,?) ON CONFLICT(scope,period) DO UPDATE SET n=n+excluded.n",
                         (scope,period,size))
        conn.execute("DELETE FROM usage WHERE period < ?", (day[:7],))
    return True


def byte_range(header, size):
    if header is None:
        return 0, size-1
    match = re.fullmatch(r"bytes=([0-9]{1,18})-([0-9]{0,18})",header)
    if not match:
        raise ValueError()
    start = int(match[1])
    end = min(int(match[2]), size-1) if match[2] else size-1
    if start > end:
        raise ValueError()
    return start,end


class Handler(http.server.BaseHTTPRequestHandler):
    def do_HEAD(self):
        self.serve(False)

    def do_GET(self):
        self.serve(True)

    def serve(self, body):
        package = re.fullmatch(r"/updates/packages/([a-f0-9]{64})\.zip",self.path)
        if self.path == "/updates/latest.json":
            path = ROOT/"latest.json"
        elif package:
            path = ROOT/"packages"/(package[1]+".zip")
        else:
            self.send_error(404)
            return
        try:
            source = path.open("rb")
        except FileNotFoundError:
            self.send_error(404)
            return
        with source:
            size = os.fstat(source.fileno()).st_size
            requested = self.headers.get("Range") if package else None
            try:
                start,end = byte_range(requested,size)
            except ValueError:
                self.send_response(416)
                self.send_header("Content-Range",f"bytes */{size}")
                self.end_headers()
                return
            length = end-start+1
            client = hashlib.sha256(self.headers.get("X-Client-IP","unknown").encode()).hexdigest()
            if body and package and not reserve(DB,client,length):
                self.send_response(429)
                self.send_header("Retry-After","3600")
                self.end_headers()
                return
            self.send_response(206 if requested else 200)
            self.send_header("Content-Type","application/zip" if package else "application/json")
            self.send_header("Content-Length",str(length))
            self.send_header("Cache-Control","private, no-store, no-transform")
            if package:
                self.send_header("Accept-Ranges","bytes")
            if requested:
                self.send_header("Content-Range",f"bytes {start}-{end}/{size}")
            self.end_headers()
            if body:
                source.seek(start)
                try:
                    while length:
                        chunk = source.read(min(length,131072))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        length -= len(chunk)
                except (BrokenPipeError, ConnectionResetError):
                    pass

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    class UnixServer(socketserver.ThreadingMixIn,socketserver.UnixStreamServer):
        daemon_threads = True
    sock = Path("/run/honghud-origin/http.sock")
    sock.unlink(missing_ok=True)
    with UnixServer(str(sock),Handler) as server:
        sock.chmod(0o660)
        server.serve_forever()
