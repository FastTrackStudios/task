//! The one place that knows where spans, events and metrics go.
//!
//! Library crates only use `tracing`. An app calls [`init`] first thing in
//! `main` and keeps the guard until it exits.

use opentelemetry::{global, trace::TracerProvider};
use opentelemetry_otlp::{MetricExporter, SpanExporter};
use opentelemetry_sdk::{Resource, metrics::SdkMeterProvider, propagation::TraceContextPropagator, trace::SdkTracerProvider};
use tracing_subscriber::{EnvFilter, Layer, filter::LevelFilter, fmt::format::FmtSpan, layer::SubscriberExt, util::SubscriberInitExt};

/// Flushes what's still queued when dropped. Keep it alive for the whole of `main`.
pub struct Telemetry {
    export: Option<(SdkTracerProvider, SdkMeterProvider)>,
}

#[derive(Debug, thiserror::Error)]
#[error("couldn't set up the OTLP exporter: {0}")]
pub struct TelemetryError(#[from] opentelemetry_otlp::ExporterBuildError);

/// Spans and events are printed to stderr, one line per span when it
/// closes; `RUST_LOG` chooses how much.
///
/// Spans at info and above, and every metric, are also exported over OTLP
/// (HTTP) to the collector on this machine, which forwards them to
/// OpenObserve. The address is `OTEL_EXPORTER_OTLP_ENDPOINT` when set, and
/// otherwise OTLP's default, `http://localhost:4318`. `OTEL_SDK_DISABLED=true`
/// turns exporting off: tests, and machines with no collector. So does a
/// collector that doesn't answer at start (nothing listening there within
/// [`PROBE`]): said once, instead of every batch failing ("export
/// exhausted") for the whole run.
pub fn init(service: &'static str) -> Result<Telemetry, TelemetryError> {
    // RUST_LOG decides what's printed. It doesn't change what's exported.
    let printed = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let console = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_span_events(FmtSpan::CLOSE)
        .with_filter(printed);
    let registry = tracing_subscriber::registry().with(console);

    if !exporting(std::env::var("OTEL_SDK_DISABLED").ok().as_deref()) {
        registry.init();
        return Ok(Telemetry { export: None });
    }
    let endpoint = endpoint(|name| std::env::var(name).ok());
    if !answers(&endpoint) {
        registry.init();
        tracing::info!(%endpoint, "telemetry not exported: no collector answers there (OTEL_EXPORTER_OTLP_ENDPOINT names one)");
        return Ok(Telemetry { export: None });
    }

    let resource = Resource::builder().with_service_name(service).build();
    let traces = SdkTracerProvider::builder()
        .with_batch_exporter(SpanExporter::builder().with_http().build()?)
        .with_resource(resource.clone())
        .build();
    let metrics = SdkMeterProvider::builder()
        .with_periodic_exporter(MetricExporter::builder().with_http().build()?)
        .with_resource(resource)
        .build();
    global::set_text_map_propagator(TraceContextPropagator::new());
    registry
        .with(
            tracing_opentelemetry::layer()
                .with_tracer(traces.tracer(service))
                .with_filter(quiet_dependencies(LevelFilter::INFO)),
        )
        .with(tracing_opentelemetry::MetricsLayer::new(metrics.clone())) // every metric, at any level
        .init();
    Ok(Telemetry {
        export: Some((traces, metrics)),
    })
}

/// What's printed when `RUST_LOG` isn't set: info, but not the document
/// library's own span closes. Loro instruments its internals at info, and
/// a long-running app printed every one: 250 MB in 35 minutes headless.
pub const DEFAULT_FILTER: &str = "info,loro_internal=warn,loro=warn";

/// `level`, with the dependencies that instrument their insides at it
/// (Loro) held at warn: what's exported.
fn quiet_dependencies(level: LevelFilter) -> tracing_subscriber::filter::Targets {
    tracing_subscriber::filter::Targets::new()
        .with_default(level)
        .with_target("loro_internal", LevelFilter::WARN)
        .with_target("loro", LevelFilter::WARN)
}

/// How long the collector has to answer at start, unless
/// `TASK_OTLP_PROBE_MS` says otherwise (a phone over a tailnet relay
/// can take longer than a machine's own collector).
pub const PROBE: std::time::Duration = std::time::Duration::from_millis(300);

fn probe() -> std::time::Duration {
    std::env::var("TASK_OTLP_PROBE_MS")
        .ok()
        .and_then(|ms| ms.trim().parse::<u64>().ok())
        .map_or(PROBE, std::time::Duration::from_millis)
}

/// Where spans and metrics are sent, as the exporters read it from `var`:
/// the traces' own endpoint, else the shared one, else OTLP's default.
fn endpoint(var: impl Fn(&str) -> Option<String>) -> String {
    ["OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", "OTEL_EXPORTER_OTLP_ENDPOINT"]
        .into_iter()
        .find_map(|name| var(name).filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| "http://localhost:4318".into())
}

/// The host and port an endpoint URL names (`http://host:4318/v1/traces`
/// → `host:4318`; no port: 80 for http, 443 for https).
fn host_and_port(endpoint: &str) -> Option<String> {
    let endpoint = endpoint.trim();
    let (port, rest) = match endpoint.split_once("://") {
        Some((scheme, rest)) => (if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 }, rest),
        None => (80, endpoint),
    };
    let authority = rest.split(['/', '?', '#']).next().filter(|authority| !authority.is_empty())?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let has_port = authority
        .rsplit_once(':')
        .is_some_and(|(host, port)| !host.ends_with(':') && port.parse::<u16>().is_ok() && !host.is_empty());
    Some(if has_port {
        authority.to_string()
    } else {
        format!("{authority}:{port}")
    })
}

/// Whether anything listens at `endpoint`: a TCP connection within
/// [`PROBE`] (or `TASK_OTLP_PROBE_MS`) to any of its addresses.
fn answers(endpoint: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some(address) = host_and_port(endpoint) else { return false };
    address
        .to_socket_addrs()
        .is_ok_and(|mut addresses| addresses.any(|at| TcpStream::connect_timeout(&at, probe()).is_ok()))
}

/// OpenTelemetry's own switch: export unless `OTEL_SDK_DISABLED` is `true`.
fn exporting(sdk_disabled: Option<&str>) -> bool {
    !sdk_disabled.is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

impl Telemetry {
    /// Whether spans go anywhere: a collector answered at start.
    pub fn exporting(&self) -> bool {
        self.export.is_some()
    }

    /// Send what's queued now rather than with the next batch: for spans
    /// that must not wait (a crash report, when the app may go down again).
    pub fn flush(&self) {
        if let Some((traces, _)) = &self.export
            && let Err(why) = traces.force_flush()
        {
            tracing::debug!(error = %why, "telemetry: flush failed");
        }
    }
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        if let Some((traces, metrics)) = self.export.take() {
            // Shutting down flushes. If the collector is down there's nobody
            // to tell, and the app is exiting either way.
            let _ = traces.shutdown();
            let _ = metrics.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::exporting;

    /// The endpoint the exporters use, and the address probed for it.
    #[test]
    fn the_collector_probed_is_the_one_exported_to() {
        use super::{endpoint, host_and_port};
        assert_eq!(endpoint(|_| None), "http://localhost:4318", "OTLP's default");
        assert_eq!(
            endpoint(|name| (name == "OTEL_EXPORTER_OTLP_ENDPOINT").then(|| "http://box:4318".into())),
            "http://box:4318"
        );
        assert_eq!(
            endpoint(|name| Some(if name.contains("TRACES") {
                "http://traces:1".into()
            } else {
                "http://box:4318".into()
            })),
            "http://traces:1",
            "the traces' own first"
        );
        assert_eq!(endpoint(|_| Some("  ".into())), "http://localhost:4318", "empty is unset");
        assert_eq!(host_and_port("http://localhost:4318").as_deref(), Some("localhost:4318"));
        assert_eq!(host_and_port("http://box:4318/v1/traces").as_deref(), Some("box:4318"));
        assert_eq!(host_and_port("https://otel.example").as_deref(), Some("otel.example:443"));
        assert_eq!(host_and_port("http://user:pw@box/x").as_deref(), Some("box:80"));
        assert_eq!(host_and_port("http://[::1]:4318").as_deref(), Some("[::1]:4318"));
        assert_eq!(host_and_port("http://").as_deref(), None);
    }

    /// Nothing listening: not exported. A listener: exported.
    #[test]
    fn a_collector_that_answers_is_exported_to_and_one_that_doesnt_isnt() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let open = format!("http://{}", listener.local_addr().unwrap());
        assert!(super::answers(&open));
        drop(listener);
        assert!(!super::answers(&open), "nothing listens there now");
    }

    #[test]
    fn it_exports_unless_told_not_to() {
        assert!(exporting(None));
        // Loro's own info spans aren't printed or exported by default.
        let filter = tracing_subscriber::EnvFilter::new(super::DEFAULT_FILTER);
        assert!(filter.to_string().contains("loro_internal=warn"), "{filter}");
        let exported = super::quiet_dependencies(super::LevelFilter::INFO);
        assert!(
            !exported.would_enable("loro_internal::oplog", &tracing::Level::INFO) && exported.would_enable("task", &tracing::Level::INFO)
        );
        assert!(exporting(Some("false")) && exporting(Some("")));
        assert!(!exporting(Some("true")) && !exporting(Some("TRUE")) && !exporting(Some(" true ")));
    }
}
