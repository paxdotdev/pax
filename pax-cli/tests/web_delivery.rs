//! Exercise the installed command surface against a local, versioned release.
use flate2::{write::GzEncoder, Compression};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Output};
use std::thread;
use tempfile::tempdir;

const CLI: &str = env!("CARGO_BIN_EXE_pax-cli");
const BOOT: &str = "pax-cartridge_bg.wasm";
const APP: &str = "split_application.wasm";
const EMPTY: &[u8] = b"\0asm\x01\0\0\0";
const CUSTOM: &[u8] = b"\0asm\x01\0\0\0\0\x02\x01a";
const OFFERS: [&str; 5] = ["identity", "gzip", "br, gzip", "br;q=0, gzip", "identity"];

fn respond(mut stream: TcpStream, n: usize, case: &str) -> bool {
    let mut request = BufReader::new(&stream).lines().map(Result::unwrap);
    let Some(line) = request.next() else {
        return false;
    };
    let (name, bytes) = if n < 5 { (BOOT, EMPTY) } else { (APP, CUSTOM) };
    assert_eq!(line, format!("GET /release/a%20b/{name} HTTP/1.1"));
    let offer = request
        .take_while(|s| !s.is_empty())
        .find_map(|s| {
            let (k, v) = s.split_once(':')?;
            k.eq_ignore_ascii_case("accept-encoding")
                .then(|| v.trim().to_owned())
        })
        .unwrap();
    assert_eq!(offer, OFFERS[n % 5]);
    let mut status = "200 OK";
    let mut mime = "application/wasm";
    let mut vary = "Vary: Origin, accept-ENCODING\r\n";
    let mut coding = match offer.as_str() {
        "identity" => "",
        "br, gzip" if case != "fallback" => "br",
        _ => "gzip",
    };
    let mut bytes = bytes;
    match case {
        "raw" => {
            coding = "";
            vary = "";
        }
        "stale" => bytes = CUSTOM,
        "html" if n == 0 => mime = "text/html",
        "ambiguous" if n == 0 => mime = "application/wasm\r\nContent-Type: text/html",
        "leak" if n == 4 => coding = "gzip",
        "q0" if n == 3 => coding = "br",
        "vary" if n == 0 => vary = "Vary: Origin\r\n",
        "redirect" if n == 0 => {
            status = "302 Found";
            vary = "Location: /other\r\n";
        }
        _ => {}
    }
    let mut body = match coding {
        "gzip" => {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(bytes).unwrap();
            encoder.finish().unwrap()
        }
        "br" => {
            let mut encoded = Vec::new();
            brotli::BrotliCompress(&mut &bytes[..], &mut encoded, &Default::default()).unwrap();
            encoded
        }
        _ => bytes.to_vec(),
    };
    match case {
        "corrupt" if n == 2 => {
            body.pop();
        }
        "oversized" if n == 1 => {
            let empty = GzEncoder::new(Vec::new(), Compression::fast())
                .finish()
                .unwrap();
            body.extend(empty.repeat(3500));
        }
        "missing" if n == 1 => coding = "",
        "double" if n == 1 => coding = "gzip, gzip",
        _ => {}
    }
    let encoding = if coding.is_empty() {
        String::new()
    } else {
        format!("Content-Encoding: {coding}\r\n")
    };
    // Close-delimited bodies require counting actual bytes rather than trusting Content-Length.
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\n{vary}{encoding}Connection: close\r\n\r\n"
    )
    .into_bytes();
    response.extend(body);
    stream.write_all(&response).unwrap();
    true
}

fn verify(case: &'static str, strict: bool) -> Output {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(BOOT), EMPTY).unwrap();
    if case == "split" {
        fs::write(dir.path().join("__wasm_split.js"), "adapter").unwrap();
        fs::write(dir.path().join(APP), CUSTOM).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        for (n, conn) in listener.incoming().enumerate() {
            if !respond(conn.unwrap(), n, case) {
                return n;
            }
        }
        unreachable!()
    });
    let mut command = Command::new(CLI);
    command
        .env("NO_PROXY", "127.0.0.1")
        .args([
            "web",
            "verify",
            "--base-url",
            &format!("http://{addr}/release/a%20b"),
            "--dir",
        ])
        .arg(dir.path());
    if strict {
        command.arg("--require-br");
    }
    let output = command.output().unwrap();
    // An empty request lets the server exit even if the CLI failed early.
    drop(TcpStream::connect(addr));
    assert_eq!(
        server.join().unwrap(),
        if case == "split" { 10 } else { 5 },
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn verifies_split_release_and_distinguishes_gzip_fallback() {
    let output = verify("split", true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains("12 decoded bytes") && report.contains("8 decoded bytes"));
    assert!(verify("fallback", false).status.success());
    assert!(!verify("fallback", true).status.success());
}

#[test]
fn rejects_misconfigured_hosts_and_reports_the_cause() {
    for (case, reason) in [
        ("raw", "no compression"),
        ("stale", "exceeds the local module"),
        ("leak", "Unacceptable"),
        ("q0", "Unacceptable"),
        ("vary", "Vary: Accept-Encoding"),
        ("oversized", "invalid module"),
        ("missing", "differ"),
        ("double", "Unacceptable"),
        ("html", "application/wasm"),
        ("ambiguous", "application/wasm"),
        ("redirect", "302"),
        ("corrupt", "invalid module"),
    ] {
        let output = verify(case, false);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            !output.status.success() && error.contains(reason),
            "{case}: {error}"
        );
    }
}

#[test]
fn rejects_ambiguous_urls_before_network_access() {
    for base in [
        "file:///tmp/",
        "https://name:secret@example.org/",
        "https://example.org/?x",
        "https://example.org/#foo",
        "relative/path",
    ] {
        let output = Command::new(CLI)
            .args(["web", "verify", "--dir", ".", "--base-url", base])
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            !output.status.success() && error.contains("HTTP(S)") && !error.contains("secret"),
            "{error}"
        );
    }
}

#[test]
fn non_web_release_fails_before_compilation() {
    let dir = tempdir().unwrap();
    let output = Command::new(CLI)
        .current_dir(dir.path())
        .env("PAX_TELEMETRY", "off")
        .env("PAX_API_BASE_URL", "http://127.0.0.1:1")
        .args(["build", "--release", "--precompress", "--target", "linux"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--precompress requires"));
    assert!(!dir.path().join(".pax").exists());
}
