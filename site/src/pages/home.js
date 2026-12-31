// / — the landing page. Copy and decisions: spec/WEBSITE_LANDING.md.
import { html } from "lit";
import { unsafeHTML } from "lit/directives/unsafe-html.js";
import { renderMarkdown } from "../docs/markdown.js";
import { icon } from "../icons.js";
import { footer, header } from "../shell.js";

export const meta = {
  path: "/",
  title: "rws: web server, reverse proxy and automatic HTTPS",
  description:
    "rws serves static files, gets Let's Encrypt certificates and load balances your apps from one TOML file. HTTP/3, auth, rate limits and a Gateway API controller. MIT licensed.",
};

// The same configs the README shows: real keys, checked by `rws --check`.
const MODES = [
  {
    tab: "Static files",
    result: "Serves the folder on port 7878 with directory listings, ETags, byte ranges and compression.",
    code: "```bash\ncd my-site && rws\n```",
  },
  {
    tab: "Automatic HTTPS",
    result: "Gets certificates from Let's Encrypt on first start, serves HTTP/2 and HTTP/3, redirects HTTP and renews in the background.",
    code: `\`\`\`toml title="rws.config.toml"
port               = 443
http_redirect_port = 80

[acme]
domains = ["example.com", "www.example.com"]
email   = "you@example.com"
\`\`\``,
  },
  {
    tab: "Reverse proxy",
    result: "Balances two backends by open connections, checks their health and puts a rate limit and a token in front.",
    code: `\`\`\`toml title="rws.config.toml"
[[upstream]]
name     = "app"
backends = ["10.0.0.10:8080", "10.0.0.11:8080"]
strategy = "least_connections"

  [upstream.health_check]
  path = "/healthz"

[[route]]
  [route.match]
  host = "api.example.com"
  path = "/v1/*"

  [route.action]
  type     = "proxy"
  upstream = "app"

  [route.middleware]
  rate_limit = { max_requests = 500, window_secs = 60 }
  auth       = { type = "bearer", token_env = "API_TOKEN" }
\`\`\``,
  },
];

const INSTALL = [
  { tab: "Script", os: "linux", code: "```bash\ncurl -fsSL https://rws8.tech/install.sh | sh\n```", note: "Linux and macOS. Checks the release checksum, installs to /usr/local/bin or ~/.local/bin.", link: ["https://github.com/bohdaq/rust-web-server/blob/main/install.sh", "Read the script"] },
  { tab: "Homebrew", os: "mac", code: "```bash\nbrew tap bohdaq/tap\nbrew trust bohdaq/tap\nbrew install bohdaq/tap/rws\n```", note: "macOS and Linux, x86_64 and arm64. Homebrew 6 and older: the last line alone.", link: ["/docs/getting-started/installation/#homebrew", "Upgrading from the old tap"] },
  { tab: "Cargo", os: "windows", code: "```bash\ncargo binstall rust-web-server\n```", note: "Prebuilt binary through cargo binstall; works on Windows too." },
  { tab: "Docker", os: "", code: '```bash\ndocker run -p 7878:7878 -v "$PWD:/srv" bohdaq/rws\n```', note: "linux/amd64 and linux/arm64, also on ghcr.io/bohdaq/rws." },
  { tab: "apt / dnf", os: "", code: "```bash\nsudo apt install rws    # or: sudo dnf install rws\n```", note: "After adding the repository; installs and starts the rws service.", link: ["/docs/deployment/systemd/#install-from-a-package", "Add the repository"] },
];

const TILES = [
  ["stack", "One process instead of four", "Static files, certificates, redirects and the proxy run in one binary; no certbot, cron job or sidecar.", "/docs/getting-started/features/"],
  ["certificate", "Certificates that look after themselves", "Ordered on first start, renewed at two thirds of their lifetime, reloaded without dropping connections. HTTP-01, TLS-ALPN-01 and DNS-01.", "/docs/features/acme/"],
  ["arrows-split", "Traffic you can steer", "Round robin, least connections, IP hash, weights, health checks, retries, circuit breakers, sticky sessions and canary splits.", "/docs/proxy/load-balancing/"],
  ["shield-check", "Protection on by config", "Bearer, JWT and basic auth that fail closed, rate limits, IP allow and deny lists, request size limits.", "/docs/features/auth/"],
  ["chart-line", "Answers you can measure", "Prometheus metrics with native histograms, OpenTelemetry traces and metrics, JSON access logs.", "/docs/features/metrics/"],
  ["users", "See who visits, without a tracker", "The admin UI shows live metrics, config and a Traffic page: visitors, referrers, countries, AI agents and bots, from the access log, with no script on your pages.", "/docs/deployment/traffic/"],
  ["cube", "Kubernetes without another controller", "Built with gateway-api, rws is the Gateway API controller and data plane: HTTP, gRPC, TLS, TCP and UDP routes, installed with the Helm chart.", "/docs/deployment/kubernetes-gateway-api/"],
];

const STEPS = [
  ["Install one binary", html`Homebrew, Cargo, Docker, apt or dnf. Static builds for Linux, plus macOS and Windows.`],
  ["Write one file", html`Put what you need in <code>rws.config.toml</code>. <code>rws --check</code> validates it before anything starts.`],
  ["Run rws", html`It serves and gets certificates, and reloads on <code>SIGHUP</code>, or by itself when the file changes with <code>watch = true</code>.`],
];

const STATS = [
  ["96,670", "req/s", "1 KiB static file. nginx: 81,161. Caddy: 18,592."],
  ["16.9", "µs", "CPU per static request. nginx: 25.1 µs."],
  ["1.9×", "", "Gateway API throughput of the next gateway: 38,501 vs 20,225 req/s (kgateway)."],
];

const PROOF = [
  ["h2spec: 146 of 146 HTTP/2 conformance tests", "https://github.com/bohdaq/rust-web-server/blob/main/ci/e2e/h2spec.sh"],
  ["Gateway API: the v1.7.0 conformance suite in CI, all five Gateway profiles (listed upstream at v1.6.3)", "https://github.com/kubernetes-sigs/gateway-api/pull/5430"],
  ["ACME tested end to end against Pebble, Let's Encrypt's test CA", "https://github.com/bohdaq/rust-web-server/blob/main/ci/e2e/acme_pebble.sh"],
  ["Every parser of untrusted input is fuzzed", "https://github.com/bohdaq/rust-web-server/tree/main/fuzz"],
  ["Releases carry build attestations and a cosign signature", "/docs/getting-started/installation/#verifying-a-release"],
  ["MSRV pinned at Rust 1.99, MIT licensed", "https://github.com/bohdaq/rust-web-server/blob/main/LICENSE"],
];

const CONS = [
  ["More memory than nginx.", "nginx uses the least memory in every benchmark scenario; rws trades some for speed."],
  ["A young project.", "18.0.0 shipped on 2026-10-26, with frequent releases since. Pin a version and read the changelog."],
  ["A small ecosystem.", "No plugin catalogue like Caddy's or nginx's modules: extend it in Rust or with WASM plugins."],
  ["Its own HTTP stack.", "Tower middleware works only through opt-in adapters, and Docker-label discovery (Traefik's strength) isn't there."],
];

const LIBRARY = `\`\`\`rust title="src/main.rs"
use rust_web_server::prelude::*;

fn hello(_req: &Request, _params: &PathParams, _conn: &ConnectionInfo, _state: &()) -> Response {
    Response::text(STATUS_CODE_REASON_PHRASE.n200_ok, "Hello, world!")
}

#[tokio::main]
async fn main() {
    let app = routes! {
        App::with_state(()),
        GET "/hello" => hello,
    };
    let (listener, pool) = Server::setup().unwrap();
    tokio::join!(
        Server::run_tls(listener, pool, app.clone()),
        Server::run_quic(app),
        Server::run_redirect(),
    );
}
\`\`\``;

export const FAQ = [
  ["Is rws a replacement for nginx?", "For most small and medium sites, yes: static files, the reverse proxy, automatic HTTPS, auth and rate limits in one file. nginx still uses less memory and has more modules; see rws vs nginx vs Caddy in the docs.", "/docs/reference/compare/"],
  ["How is rws different from nginx or Caddy?", "One binary covers static files, certificates, the reverse proxy and a Kubernetes gateway, configured in TOML. When config runs out, the same engine is a Rust library, so you don't switch tools.", "/docs/reference/compare/"],
  ["Is it ready for production?", "It runs the HTTP/2 conformance suite, the Gateway API suite and ACME against Pebble on every change, and fuzzes its parsers. It is a younger project than nginx; read the changelog and pin a version."],
  ["Does it run on Windows?", "Yes. There are prebuilt binaries for Windows, Linux (static, any distribution) and macOS, and it can run as a Windows service."],
  ["What does it cost?", "Nothing. rws is MIT licensed, with no paid tier."],
  ["How do I upgrade?", "Replace the binary and restart, or reload. Breaking changes are listed in the changelog with a migration guide per major version."],
  ["Does it support HTTP/3?", "Yes, over QUIC on the same port as HTTPS, alongside HTTP/2 and HTTP/1.1."],
  ["Can I run it on Kubernetes?", "Yes: as a plain Deployment from the container image, or as a Gateway API controller (passes the v1.7.0 conformance suite) with the Helm chart."],
  ["Can my AI coding agent use these docs?", "Yes. llms.txt and llms-full.txt cover every page, and an agent skill pack lives at /agents/."],
  ["What if I outgrow the config file?", "Use the rust-web-server crate: the config file's features are library types you can compose in code."],
  ["How do I remove it?", "Delete the binary and the config file. rws keeps nothing else, except certificates under .rws/acme/ if you used ACME."],
];

const TAGLINE = ["One binary serves your files, gets your certificates", "and routes your traffic. One file tells it how."];

// Real output of `rws` in a folder, condensed (the startup help text is left
// out). The version line shows the newest release: prerender.js calls
// setVersion() with it.
let version = "18.36.1";
export function setVersion(v) {
  if (v) version = v;
}
const terminal = () => [
  { cmd: "cd my-site && rws" },
  { out: `rws ${version} · no rws.config.toml: defaults, environment and flags` },
  { out: "Serving files from /home/me/site" },
  { out: "Server is up and running at: http://localhost:7878", accent: true },
  { cmd: "curl -I http://localhost:7878" },
  { out: "HTTP/1.1 200 OK", accent: true },
  { out: "Accept-Ranges: bytes" },
];

async function code(md) {
  return unsafeHTML((await renderMarkdown(md)).html);
}

async function tabGroup(label, items, id) {
  const panels = await Promise.all(items.map((item) => code(item.code)));
  return html`
    <div id=${id}>
      <lit-material-tabs aria-label=${label}>
        ${items.map((item) => html`<lit-material-tab data-os=${item.os ?? ""}>${item.tab}</lit-material-tab>`)}
      </lit-material-tabs>
      ${items.map(
        (item, i) => html`
          <lit-material-tab-panel class="tab-panel" ?selected=${i === 0}>
            ${panels[i]}
            <p class="tab-note">${item.result ?? item.note}${item.link ? html` <a href=${item.link[0]}>${item.link[1]}</a>.` : ""}</p>
          </lit-material-tab-panel>`,
      )}
    </div>`;
}

async function installAction(id) {
  return html`
    <div class="install">
      <button class="button-filled" type="button" data-install-toggle aria-expanded="false" aria-controls=${id}>
        ${unsafeHTML(icon("download-simple"))} Install rws
      </button>
      <a class="text-link" href="/docs/getting-started/quick-start/">Read the docs ${unsafeHTML(icon("arrow-right"))}</a>
    </div>
    <div class="install-panel" id=${id} hidden>${await tabGroup("Install rws", INSTALL, `${id}-tabs`)}</div>`;
}

export async function render() {
  const [heroInstall, finalInstall, modes, library] = await Promise.all([
    installAction("install-hero"),
    installAction("install-final"),
    tabGroup("Configuration examples", MODES, "modes"),
    code(LIBRARY),
  ]);
  return html`
    ${header(meta.path)}
    <main id="main">
      <section class="hero container">
        <div class="hero-text">
          <h1 class="hero-heading">The web server that gets <br />its own certificates <br />and routes your apps</h1>
          <p class="lead">rws is a free, open-source (MIT) web server and reverse proxy in one binary: it serves static files, gets and renews Let's Encrypt certificates on its own, load balances your apps and adds auth and rate limits, all from one <code>rws.config.toml</code>. It runs on Linux, macOS and Windows, speaks HTTP/1.1, HTTP/2 and HTTP/3, and is also a Rust crate for building apps.</p>
          ${heroInstall}
          <p class="replaces">Instead of nginx with certbot and a cron job, Caddy, or Traefik in front of your app. <a href="/docs/reference/compare/">How it compares</a> · <a href="/why/">When to pick something else</a></p>
          <p class="proof-line"><a href="/benchmarks/">96,670 req/s, ahead of nginx</a> · <a href="/docs/deployment/kubernetes-gateway-api/">Gateway API v1.7.0 conformance suite</a> · h2spec 146 of 146 · <a href="https://github.com/bohdaq/rust-web-server">MIT licensed, on GitHub</a></p>
        </div>
        <div class="terminal" role="img" aria-label="A terminal: running rws in a folder starts a server on port 7878, and curl gets HTTP 200 OK.">
          <div class="terminal-bar" aria-hidden="true"><span></span><span></span><span></span></div>
          <pre aria-hidden="true" data-terminal=${JSON.stringify(terminal())}>${terminal().map((l) =>
            l.cmd ? html`<span class="t-line"><span class="t-prompt">$ </span>${l.cmd}</span>` : html`<span class=${l.accent ? "t-line t-accent" : "t-line t-out"}>${l.out}</span>`,
          )}</pre>
        </div>
      </section>

      <section class="section container reveal" aria-labelledby="modes-title">
        <h2 id="modes-title" class="section-title">Three jobs, three short configs</h2>
        ${modes}
      </section>

      <section class="tagline container" aria-label="What rws does">
        <p class="tagline-text">${TAGLINE.map(
          (line) => html`<span class="tagline-line">${line.split(" ").map((w) => html`<span class="word">${w}</span> `)}</span>`,
        )}</p>
      </section>

      <section class="section container reveal" aria-labelledby="box-title">
        <h2 id="box-title" class="section-title">What's in the box</h2>
        <div class="tiles">
          ${TILES.map(
            ([name, title, body, href]) => html`
              <a class="tile" href=${href}>
                <span class="tile-icon">${unsafeHTML(icon(name))}</span>
                <h3>${title}</h3>
                <p>${body}</p>
              </a>`,
          )}
        </div>
      </section>

      <section class="section container reveal" aria-labelledby="how-title">
        <h2 id="how-title" class="section-title">How it works</h2>
        <ol class="steps">
          ${STEPS.map(([title, body], i) => html`<li><span class="step-number">${i + 1}</span><h3>${title}</h3><p>${body}</p></li>`)}
        </ol>
      </section>

      <section class="section container reveal" aria-labelledby="perf-title">
        <h2 id="perf-title" class="section-title">Fast where it counts</h2>
        <p class="section-lead">Same 4 CPU runner, same load: HTTP/1.1, 64 connections, 20 seconds per scenario. Static numbers measured on 2026-10-26 (rws 18.0.0, Caddy 2.11.7); gateway numbers with rws 18.8.1.</p>
        <div class="stats">
          ${STATS.map(([n, unit, caption]) => html`<div class="stat"><p class="stat-number">${n}<span>${unit}</span></p><p class="stat-caption">${caption}</p></div>`)}
        </div>
        <a class="text-link" href="/benchmarks/">See every scenario and how to reproduce it ${unsafeHTML(icon("arrow-right"))}</a>
      </section>

      <section class="section container reveal" aria-labelledby="open-title">
        <h2 id="open-title" class="section-title">Built in the open</h2>
        <ul class="proof-list">
          ${PROOF.map(([text, href]) => html`<li>${unsafeHTML(icon("check-circle"))}<a href=${href}>${text}</a></li>`)}
        </ul>
      </section>

      <section class="section container reveal" aria-labelledby="fit-title">
        <h2 id="fit-title" class="section-title">Where it isn't the best fit</h2>
        <ul class="cons-list">
          ${CONS.map(([title, body]) => html`<li><strong>${title}</strong> ${body}</li>`)}
        </ul>
        <a class="text-link" href="/why/#else-title">When another server is the better choice ${unsafeHTML(icon("arrow-right"))}</a>
      </section>

      <section class="section container reveal library" aria-labelledby="lib-title">
        <div>
          <h2 id="lib-title" class="section-title">When config isn't enough, it's a crate</h2>
          <p class="section-lead">The same engine is <code>rust-web-server</code> on crates.io: routes with typed extractors, one <code>Middleware</code> trait, an MCP server, OAuth, OIDC and SAML, an async ORM and background jobs, without hyper, Tower or Axum underneath.</p>
          <a class="text-link" href="/docs/getting-started/library-quick-start/">Build an app in five steps ${unsafeHTML(icon("arrow-right"))}</a>
        </div>
        <div>${library}</div>
      </section>

      <section class="section container reveal" aria-labelledby="faq-title">
        <h2 id="faq-title" class="section-title">Questions</h2>
        <div class="faq">
          ${FAQ.map(([q, a, href]) => html`<details><summary>${q}${unsafeHTML(icon("plus"))}</summary><p>${a}${href ? html` <a href=${href}>Compare them</a>.` : ""}</p></details>`)}
        </div>
      </section>

      <section class="final-cta container reveal" aria-labelledby="final-title">
        <h2 id="final-title" class="section-title">Run it in one minute</h2>
        ${finalInstall}
        <p class="proof-line">MIT licensed. One binary. Remove it by deleting one file.</p>
      </section>
    </main>
    ${footer()}`;
}

// schema.org: the FAQ for answer engines, and the software itself.
export function structuredData(version) {
  return [
    {
      "@context": "https://schema.org",
      "@type": "Organization",
      "@id": "https://rws8.tech/#organization",
      name: "rust-web-server",
      alternateName: "rws",
      url: "https://rws8.tech/",
      logo: "https://rws8.tech/brand/icon-orange.svg",
      sameAs: [
        "https://github.com/bohdaq/rust-web-server",
        "https://crates.io/crates/rust-web-server",
        "https://docs.rs/rust-web-server",
        "https://hub.docker.com/r/bohdaq/rws",
        "https://hitop.rws8.tech/",
        "https://lit.rws8.tech/",
      ],
    },
    {
      "@context": "https://schema.org",
      "@type": "WebSite",
      "@id": "https://rws8.tech/#website",
      name: "rws",
      url: "https://rws8.tech/",
      inLanguage: "en",
      publisher: { "@id": "https://rws8.tech/#organization" },
    },
    {
      "@context": "https://schema.org",
      "@type": "SoftwareApplication",
      name: "rust-web-server (rws)",
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Linux, macOS, Windows",
      softwareVersion: version,
      license: "https://opensource.org/licenses/MIT",
      downloadUrl: "https://github.com/bohdaq/rust-web-server/releases/latest",
      codeRepository: "https://github.com/bohdaq/rust-web-server",
      author: { "@id": "https://rws8.tech/#organization" },
      url: "https://rws8.tech/",
      offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
    },
    {
      "@context": "https://schema.org",
      "@type": "FAQPage",
      mainEntity: FAQ.map(([q, a]) => ({ "@type": "Question", name: q, acceptedAnswer: { "@type": "Answer", text: a } })),
    },
  ];
}
