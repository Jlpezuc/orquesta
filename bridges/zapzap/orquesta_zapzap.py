"""Abre ZapZap con el puente de Orquesta: un socket Unix privado con operaciones fijas (ver wa.js).

No modifica ZapZap ni su perfil: lo ejecuta tal cual y, cuando ya está en marcha, añade el socket. Si algo del
puente falla, ZapZap sigue funcionando igual que siempre. Solo depende de Qt, no de la estructura de ZapZap.
"""

import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PROTOCOL = 1
OPS = {"status", "chats", "read", "search", "send", "seen", "resolve"}


def socket_path():
    state = os.environ.get("ORQUESTA_STATE_DIR")
    base = state or os.path.join(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}", "orquesta")
    os.makedirs(base, mode=0o700, exist_ok=True)
    return os.path.join(base, "zapzap.sock")


class Bridge:
    def __init__(self, app):
        from PyQt6.QtCore import QTimer
        from PyQt6.QtNetwork import QLocalServer

        self.app = app
        self.jobs = {}
        self.next = 0
        with open(os.path.join(HERE, "wa.js"), encoding="utf-8") as f:
            self.js = f.read()
        path = socket_path()
        QLocalServer.removeServer(path)
        self.server = QLocalServer(app)
        self.server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
        if not self.server.listen(path):
            raise RuntimeError(self.server.errorString())
        self.server.newConnection.connect(self.accept)
        # ¿el usuario llegó a ver la ventana? (si no, Orquesta puede cerrarlo cuando ya no lo use)
        self.shown = False
        self.watch = QTimer(app)
        self.watch.timeout.connect(self.look)
        self.watch.start(2000)
        self.timer = QTimer(app)
        self.timer.setInterval(120)
        self.timer.timeout.connect(self.poll)
        app.aboutToQuit.connect(self.server.close)

    def look(self):
        if any(w.isVisible() for w in self.app.topLevelWidgets()):
            self.shown = True
            self.watch.stop()

    def accept(self):
        while self.server.hasPendingConnections():
            conn = self.server.nextPendingConnection()
            conn.readyRead.connect(lambda c=conn: self.read(c))
            conn.disconnected.connect(conn.deleteLater)

    def read(self, conn):
        while conn.canReadLine():
            try:
                req = json.loads(bytes(conn.readLine()))
                self.start(conn, req)
            except Exception as e:  # noqa: BLE001
                self.reply(conn, None, error=str(e))

    def reply(self, conn, rid, ok=None, error=None):
        out = {"id": rid, "error": error} if error is not None else {"id": rid, "ok": ok}
        try:
            conn.write((json.dumps(out, ensure_ascii=False) + "\n").encode())
            conn.flush()
        except RuntimeError:  # el otro lado ya se fue
            pass

    def pages(self):
        """Páginas de WhatsApp abiertas (una por cuenta de ZapZap)."""
        from PyQt6.QtWebEngineWidgets import QWebEngineView

        out = []
        for w in self.app.allWidgets():
            if isinstance(w, QWebEngineView):
                try:
                    if w.page().url().host() == "web.whatsapp.com":
                        out.append((w.page().profile().storageName() or "0", w.page()))
                except RuntimeError:
                    continue
        out.sort(key=lambda p: p[0])
        return out

    def start(self, conn, req):
        rid, op, args = req.get("id"), req.get("op"), req.get("args") or {}
        if op not in OPS:
            return self.reply(conn, rid, error=f"operación desconocida: {op}")
        pages = self.pages()
        if op == "status" and not args.get("line"):
            return self.status(conn, rid, pages)
        page = next((p for n, p in pages if n == args.get("line")), None) if args.get("line") else (pages[0][1] if pages else None)
        if page is None:
            return self.reply(conn, rid, error="WhatsApp aún no carga en ZapZap")
        self.run(page, op, args, lambda ok, err: self.reply(conn, rid, ok, err))

    def status(self, conn, rid, pages):
        import zapzap

        out = {"protocol": PROTOCOL, "app": f"ZapZap {zapzap.__version__}", "shown": self.shown, "lines": []}
        left = [len(pages)]
        if not pages:
            return self.reply(conn, rid, out)

        def one(name):
            def done(ok, err):
                out["lines"].append({"line": name, **(ok or {"state": "error", "error": err})})
                left[0] -= 1
                if not left[0]:
                    self.reply(conn, rid, out)

            return done

        for name, page in pages:
            self.run(page, "status", {}, one(name))

    def run(self, page, op, args, done):
        """Ejecuta una operación de wa.js; el resultado se recoge por sondeo (runJavaScript no espera promesas)."""
        from time import monotonic

        self.next += 1
        key = f"{os.getpid()}-{self.next}"
        code = f"({self.js})({json.dumps(key)},{json.dumps(op)},{json.dumps(args)})"
        self.jobs[key] = {"page": page, "done": done, "until": monotonic() + 90, "asking": False}
        page.runJavaScript(code, 0)
        self.timer.start()

    def poll(self):
        from time import monotonic

        for key, job in list(self.jobs.items()):
            if monotonic() > job["until"]:
                self.finish(key, None, "WhatsApp no respondió a tiempo")
            elif not job["asking"]:
                job["asking"] = True
                take = f"(()=>{{const b=window.__orquesta;const r=b&&b[{json.dumps(key)}];if(r)delete b[{json.dumps(key)}];return r||''}})()"
                try:
                    job["page"].runJavaScript(take, 0, lambda r, k=key: self.got(k, r))
                except RuntimeError:
                    self.finish(key, None, "la ventana de WhatsApp se cerró")
        if not self.jobs:
            self.timer.stop()

    def got(self, key, raw):
        job = self.jobs.get(key)
        if not job:
            return
        job["asking"] = False
        if raw:
            r = json.loads(raw)
            self.finish(key, r.get("ok"), r.get("error"))

    def finish(self, key, ok, error):
        job = self.jobs.pop(key, None)
        if job:
            job["done"](ok, error)


def install():
    from PyQt6.QtWidgets import QApplication

    original = QApplication.exec

    def run(*_):
        app = QApplication.instance()
        try:
            app._orquesta = Bridge(app)
        except Exception as e:  # noqa: BLE001
            print(f"orquesta: sin puente: {e}", file=sys.stderr)
        return original()

    QApplication.exec = run


if __name__ == "__main__":
    sys.path[:] = [p for p in sys.path if os.path.abspath(p or ".") != HERE]
    try:
        install()
    except Exception as e:  # noqa: BLE001
        print(f"orquesta: sin puente: {e}", file=sys.stderr)
    from zapzap.__main__ import main

    sys.exit(main())
