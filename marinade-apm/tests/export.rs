use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use marinade_apm::{ApmConfig, LogFormat, setup_apm_tracing};

/// Accepts one OTLP/HTTP request, answers 200 and returns its request head.
fn collect_one_request(listener: TcpListener) -> String {
    let (mut stream, _) = listener.accept().unwrap();
    let mut received = Vec::new();
    let mut buffer = [0; 4096];
    let head_end = loop {
        let read = stream.read(&mut buffer).unwrap();
        assert!(read > 0, "the exporter closed before sending its headers");
        received.extend_from_slice(&buffer[..read]);
        if let Some(at) = received.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&received[..head_end]).to_ascii_lowercase();
    let body_length: usize = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    while received.len() < head_end + body_length {
        let read = stream.read(&mut buffer).unwrap();
        assert!(read > 0, "the exporter closed before sending its body");
        received.extend_from_slice(&buffer[..read]);
    }
    stream
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
        .unwrap();
    head
}

#[test]
fn a_span_reaches_a_loopback_collector_with_the_trimmed_bearer_token() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let apm_url = format!("http://{}/v1/traces", listener.local_addr().unwrap());
    let (sender, collected) = mpsc::channel();
    thread::spawn(move || sender.send(collect_one_request(listener)));

    let guard = setup_apm_tracing(ApmConfig {
        service_name: "export-test",
        log_level: "info",
        log_directives: "",
        log_format: LogFormat::Plain,
        apm_url: &apm_url,
        apm_token: " test-token\n",
    })
    .unwrap();
    tracing::info_span!("one unit of work").in_scope(|| {});
    drop(guard);
    let head = collected
        .recv_timeout(Duration::from_secs(10))
        .expect("no span export reached the collector within 10 s");

    assert!(head.starts_with("post /v1/traces "), "{head}");
    assert!(
        head.contains("\r\nauthorization: bearer test-token\r\n"),
        "{head}"
    );
}
