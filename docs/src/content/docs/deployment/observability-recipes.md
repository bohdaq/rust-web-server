---
title: Datadog, Splunk, Elastic, New Relic
description: Send rws's metrics, traces and access logs to Datadog, Splunk, Elastic or New Relic through an OpenTelemetry Collector — a config for each, checked in CI.
---

rws exports all three signals over OTLP/HTTP: request metrics,
[traces](/features/tracing/) and every access-log record as a log linked to
its trace ([OTLP export](/deployment/observability/#otlp-metrics-export)).
Each recipe puts an OpenTelemetry Collector between rws and the vendor:
the vendor's exporter there handles its API, its auth and its data model,
and rws needs the same three variables whichever vendor you use:

```bash
export OTEL_EXPORTER_OTLP_ENDPOINT=http://otel-collector:4318   # the collector below
export OTEL_SERVICE_NAME=web                                      # how the vendor names the service
export OTEL_LOGS_EXPORTER=otlp                                    # access logs too
rws
```

Run the [contrib distribution](https://github.com/open-telemetry/opentelemetry-collector-releases)
(`otel/opentelemetry-collector-contrib`), which has every exporter below,
as a sidecar, a DaemonSet or one shared deployment. Each config is checked
in CI (`ci/e2e/observability_recipes.py`): `otelcol-contrib validate`
passes, and the collector, run as written with the vendor's endpoints
pointed at a local stand-in, sends rws's traffic to that vendor's API paths
with the configured key.

## Datadog

Metrics, traces with APM stats, and logs through the collector's Datadog
exporter — the same intake the Datadog Agent uses:

```yaml title="otelcol-datadog.yaml"
receivers:
  otlp:
    protocols:
      http:
        endpoint: 0.0.0.0:4318

processors:
  batch: {}

connectors:
  datadog/connector: {}      # APM stats from the spans, as the Datadog Agent computes them

exporters:
  datadog:
    api:
      site: ${env:DD_SITE}   # datadoghq.com, datadoghq.eu, us5.datadoghq.com, …
      key: ${env:DD_API_KEY}

service:
  pipelines:
    traces:
      receivers: [otlp]
      processors: [batch]
      exporters: [datadog/connector, datadog]
    metrics:
      receivers: [otlp, datadog/connector]
      processors: [batch]
      exporters: [datadog]
    logs:
      receivers: [otlp]
      processors: [batch]
      exporters: [datadog]
```

Spans show up in APM under the `OTEL_SERVICE_NAME`; the request histogram
as `http.server.request.duration`; access logs in Log Explorer, each linked
to its trace. Already running the Datadog Agent? Turn on its OTLP receiver
(`otlp_config.receiver.protocols.http.endpoint: 0.0.0.0:4318` in
`datadog.yaml`) and point `OTEL_EXPORTER_OTLP_ENDPOINT` at the Agent
instead; or let the Agent scrape [`/metrics`](/features/metrics/) with its
OpenMetrics check and tail the JSON access log from stdout.

## Splunk

Access logs and metrics into Splunk Enterprise or Splunk Cloud Platform
through the HTTP Event Collector (HEC): create a HEC token allowed to write
to an events index (`rws`) and a metrics index (`rws_metrics`):

```yaml title="otelcol-splunk.yaml"
receivers:
  otlp:
    protocols:
      http:
        endpoint: 0.0.0.0:4318

processors:
  batch: {}

exporters:
  splunk_hec/logs:
    endpoint: ${env:SPLUNK_HEC_URL}      # https://splunk.example.com:8088/services/collector
    token: ${env:SPLUNK_HEC_TOKEN}
    index: rws
    source: rws
    sourcetype: rws:access
  splunk_hec/metrics:
    endpoint: ${env:SPLUNK_HEC_URL}
    token: ${env:SPLUNK_HEC_TOKEN}
    index: rws_metrics                   # a metrics index
    source: rws

service:
  pipelines:
    logs:
      receivers: [otlp]
      processors: [batch]
      exporters: [splunk_hec/logs]
    metrics:
      receivers: [otlp]
      processors: [batch]
      exporters: [splunk_hec/metrics]
```

Search with `index=rws sourcetype="rws:access"` (the log body is the
access-log line, in `log_format`), and the metrics with
`| mstats avg(_value) WHERE index=rws_metrics BY metric_name`. For a SIEM
pipeline without a collector, rws can send the access log straight to a
Splunk syslog input in [CEF](/deployment/observability/#common-event-format-cef)
over [TLS](/deployment/observability/#syslog-over-tls): Splunk's CEF
add-on parses it. Traces go to Splunk Observability Cloud rather than
the platform: add an `otlp_http` exporter for
`https://ingest.<realm>.signalfx.com/v2/trace/otlp` with an
`X-SF-Token` header.

## Elastic

All three signals into Elasticsearch, in the OpenTelemetry-native data
streams that Kibana's Observability apps (APM, Logs, Metrics) read — Elastic
Cloud, Serverless or self-managed 8.16 and later. Create an API key with
write access to `traces-*`, `metrics-*` and `logs-*`. The exporter stores
histograms as deltas only, so the collector converts rws's cumulative
ones:

```yaml title="otelcol-elastic.yaml"
receivers:
  otlp:
    protocols:
      http:
        endpoint: 0.0.0.0:4318

processors:
  batch: {}
  cumulative_to_delta: {}                # the exporter drops cumulative histograms

exporters:
  elasticsearch:
    endpoint: ${env:ELASTICSEARCH_URL}   # https://my-deployment.es.us-east-1.aws.elastic.cloud
    api_key: ${env:ELASTIC_API_KEY}
    mapping:
      mode: otel                         # OpenTelemetry-native data streams, as Kibana's Observability apps read them

service:
  pipelines:
    traces:
      receivers: [otlp]
      processors: [batch]
      exporters: [elasticsearch]
    metrics:
      receivers: [otlp]
      processors: [cumulative_to_delta, batch]
      exporters: [elasticsearch]
    logs:
      receivers: [otlp]
      processors: [batch]
      exporters: [elasticsearch]
```

The service appears in **Observability → APM** under its
`OTEL_SERVICE_NAME`, the access log in **Discover** (`logs-generic.otel-default`),
with trace links. For Filebeat setups, the JSON access log on stdout parses
with its `ndjson` parser.

## New Relic

New Relic's OTLP endpoint takes all three signals; it stores metrics as
deltas, so the collector converts rws's cumulative ones. Use an ingest
licence key:

```yaml title="otelcol-newrelic.yaml"
receivers:
  otlp:
    protocols:
      http:
        endpoint: 0.0.0.0:4318

processors:
  batch: {}
  cumulative_to_delta: {}                  # New Relic stores metrics as deltas

exporters:
  otlp_http/newrelic:
    endpoint: https://otlp.nr-data.net   # EU accounts: https://otlp.eu01.nr-data.net
    headers:
      api-key: ${env:NEW_RELIC_LICENSE_KEY}

service:
  pipelines:
    traces:
      receivers: [otlp]
      processors: [batch]
      exporters: [otlp_http/newrelic]
    metrics:
      receivers: [otlp]
      processors: [cumulative_to_delta, batch]
      exporters: [otlp_http/newrelic]
    logs:
      receivers: [otlp]
      processors: [batch]
      exporters: [otlp_http/newrelic]
```

The service appears under **APM & Services** (OpenTelemetry) with its
spans, the request histogram under **Metrics**, and access logs in **Logs**,
linked to traces.

## Checking a setup

- The collector logs every exporter error with the vendor's reply: a
  wrong key or site shows there, not in rws.
- Add a `debug` exporter (`exporters: {debug: {verbosity: basic}}`) to a
  pipeline to see what arrives from rws.
- Metrics leave every `OTEL_METRIC_EXPORT_INTERVAL` (default 60 s): set
  `15000` while trying a recipe out.
