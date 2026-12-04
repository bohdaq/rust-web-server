#!/usr/bin/env python3
"""The vendor recipes on docs/src/content/docs/deployment/observability-recipes.md,
against otelcol-contrib and the rws binary.

Every collector config on the page (a ```yaml block titled otelcol-*.yaml)
must pass `otelcol-contrib validate`, and then carry rws's traffic out in
that vendor's format: the collector runs the config as written, its vendor
endpoints pointed at a local sink (with the collector's --set or the
config's own ${env:…}), rws exports OTLP to it, and the sink must see the
vendor's API paths with the key from the config.

    ci/e2e/observability_recipes.py <rws> <otelcol-contrib>
"""
import http.server, json, os, re, shutil, socket, subprocess, sys, tempfile, threading, time, urllib.request

PAGE = os.path.join(os.path.dirname(__file__), "../../docs/src/content/docs/deployment/observability-recipes.md")
RWS, OTELCOL = (os.path.abspath(a) for a in sys.argv[1:3])
KEY = "e2e-vendor-key"

# Per config: environment, collector --set overrides, and what the sink must see:
# (path prefix, header, value) — at least one request matching each.
VENDORS = {
    "otelcol-datadog.yaml": {
        "env": {"DD_SITE": "datadoghq.com", "DD_API_KEY": KEY},
        "set": ["exporters::datadog::metrics::endpoint={sink}", "exporters::datadog::traces::endpoint={sink}",
                "exporters::datadog::logs::endpoint={sink}", "exporters::datadog::host_metadata::enabled=false"],
        "expect": [("/api/v2/series", "DD-API-KEY", KEY), ("/api/v0.2/traces", "DD-API-KEY", KEY), ("/api/v2/logs", "DD-API-KEY", KEY)],
    },
    "otelcol-splunk.yaml": {
        "env": {"SPLUNK_HEC_URL": "{sink}/services/collector", "SPLUNK_HEC_TOKEN": KEY},
        "set": [],
        "expect": [("/services/collector", "Authorization", f"Splunk {KEY}")],
        "body": [b'"sourcetype":"rws:access"', b'"index":"rws_metrics"'],
    },
    "otelcol-elastic.yaml": {
        "env": {"ELASTICSEARCH_URL": "{sink}", "ELASTIC_API_KEY": KEY},
        "set": [],
        "expect": [("/_bulk", "Authorization", f"APIKey {KEY}")],
        "body": [b"traces-generic.otel", b"logs-generic.otel", b"metrics-generic.otel"],
    },
    "otelcol-newrelic.yaml": {
        "env": {"NEW_RELIC_LICENSE_KEY": KEY},
        "set": ["exporters::otlp_http/newrelic::endpoint={sink}"],
        "expect": [("/v1/traces", "api-key", KEY), ("/v1/metrics", "api-key", KEY), ("/v1/logs", "api-key", KEY)],
    },
}


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def configs():
    text = open(PAGE).read()
    found = dict(re.findall(r'```yaml title="(otelcol-[a-z]+\.yaml)"\n(.*?)\n```', text, re.S))
    missing = set(VENDORS) ^ set(found)
    if missing:
        sys.exit(f"FAIL: configs on the page and in this script differ: {sorted(missing)}")
    return found


class Sink(http.server.ThreadingHTTPServer):
    def __init__(self):
        self.seen = []
        outer = self

        class H(http.server.BaseHTTPRequestHandler):
            def handle_one(self):
                n = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(n) if n else b""
                if self.headers.get("Content-Encoding") == "gzip":
                    import gzip
                    body = gzip.decompress(body)
                elif self.headers.get("Content-Encoding") == "deflate":
                    import zlib
                    body = zlib.decompress(body)
                elif self.headers.get("Content-Encoding") == "zstd":
                    body = b""
                outer.seen.append((self.command, self.path, dict(self.headers), body))
                if self.path.startswith("/_bulk"):
                    reply = json.dumps({"took": 1, "errors": False, "items": []}).encode()
                elif self.path == "/":
                    reply = json.dumps({"version": {"number": "8.17.0"}, "tagline": "You Know, for Search"}).encode()
                else:
                    reply = b"{}"
                self.send_response(200 if self.command != "POST" or not self.path.startswith("/api/v0.2") else 202)
                self.send_header("Content-Type", "application/json")
                self.send_header("X-Elastic-Product", "Elasticsearch")
                self.send_header("Content-Length", str(len(reply)))
                self.end_headers()
                self.wfile.write(reply)

            do_GET = do_POST = do_PUT = do_HEAD = handle_one

            def log_message(self, *a):
                pass

        super().__init__(("127.0.0.1", 0), H)
        threading.Thread(target=self.serve_forever, daemon=True).start()

    @property
    def url(self):
        return f"http://127.0.0.1:{self.server_address[1]}"


def wait_http(url, seconds=30):
    end = time.time() + seconds
    while time.time() < end:
        try:
            urllib.request.urlopen(url, timeout=1)
            return True
        except Exception:
            time.sleep(0.2)
    return False


def main():
    found = configs()
    failures = []
    work = tempfile.mkdtemp()
    try:
        for name, vendor in VENDORS.items():
            path = os.path.join(work, name)
            with open(path, "w") as f:
                f.write(found[name])
            sink = Sink()
            env = dict(os.environ, **{k: v.format(sink=sink.url) for k, v in vendor["env"].items()})
            check = subprocess.run([OTELCOL, "validate", "--config", path], env=env, capture_output=True, text=True)
            if check.returncode != 0:
                failures.append(f"{name}: otelcol-contrib validate: {check.stderr[-2000:]}")
                continue
            # The page's receiver listens on 0.0.0.0:4318; here on a free port.
            otlp = free_port()
            sets = [s.format(sink=sink.url) for s in vendor["set"]] + [f"receivers::otlp::protocols::http::endpoint=127.0.0.1:{otlp}"]
            log = open(os.path.join(work, name + ".log"), "w")
            collector = subprocess.Popen([OTELCOL, "--config", path] + [f"--set={s}" for s in sets], env=env, stdout=log, stderr=subprocess.STDOUT)
            port = free_port()
            www = os.path.join(work, "www")
            os.makedirs(www, exist_ok=True)
            with open(os.path.join(www, "index.html"), "w") as f:
                f.write("hello")
            rws_env = dict(os.environ, RWS_CONFIG_PORT=str(port), RWS_CONFIG_IP="127.0.0.1",
                           OTEL_EXPORTER_OTLP_ENDPOINT=f"http://127.0.0.1:{otlp}", OTEL_SERVICE_NAME="rws-e2e",
                           OTEL_LOGS_EXPORTER="otlp", OTEL_METRIC_EXPORT_INTERVAL="1000", OTEL_BLRP_SCHEDULE_DELAY="200")
            rws = subprocess.Popen([RWS], cwd=www, env=rws_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                if not wait_http(f"http://127.0.0.1:{port}/healthz"):
                    failures.append(f"{name}: rws didn't start")
                    continue
                time.sleep(1)  # the collector's receiver
                for p in ["/", "/missing", "/index.html"]:
                    try:
                        urllib.request.urlopen(f"http://127.0.0.1:{port}{p}", timeout=5)
                    except Exception:
                        pass
                # SIGTERM: rws sends what it holds; the collector flushes its batches on exit too.
                rws.terminate()
                rws.wait(timeout=30)

                def missing():
                    out = []
                    for prefix, header, value in vendor["expect"]:
                        if not any(p.startswith(prefix) and any(k.lower() == header.lower() and v == value for k, v in h.items()) for _, p, h, _ in list(sink.seen)):
                            out.append(f"{prefix} with {header}")
                    bodies = b"".join(b for *_, b in list(sink.seen))
                    return out + [f"body containing {needle.decode()}" for needle in vendor.get("body", []) if needle not in bodies]

                # Exporters flush on their own timers (Datadog's trace writer, batches).
                end = time.time() + 20
                while missing() and time.time() < end:
                    time.sleep(0.5)
                collector.terminate()
                collector.wait(timeout=30)
                missing = missing()
                if missing:
                    seen = sorted({p.split("?")[0] + " " + str({k: v for k, v in h.items() if k.lower() in ("authorization", "api-key", "dd-api-key")}) for _, p, h, _ in sink.seen})
                    with open(log.name) as f:
                        tail = f.read()[-3000:]
                    failures.append(f"{name}: the sink didn't get {missing}; it saw {seen}\n{tail}")
                else:
                    print(f"ok: {name}: valid, and rws's traffic reached {', '.join(e[0] for e in vendor['expect'])}")
            finally:
                for p in (rws, collector):
                    if p.poll() is None:
                        p.kill()
                sink.shutdown()
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if failures:
        print("\n\n".join("FAIL: " + f for f in failures))
        sys.exit(1)
    print("observability recipes: ok")


main()
