use super::{check_bytes, module_bytes, modules, ADAPTER, APPLICATION};
use color_eyre::eyre::{ensure, Result, WrapErr};
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE, VARY};
use reqwest::{redirect, StatusCode, Url};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

fn directory_url(input: &str) -> Result<Url> {
    let mut url = Url::parse(input).wrap_err("Expected an absolute HTTP(S) directory URL")?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Use an HTTP(S) directory URL without credentials, query or fragment"
    );
    if !url.path().ends_with('/') {
        url.path_segments_mut().unwrap().push("");
    }
    Ok(url)
}

pub(super) fn run(dir: &Path, base: &str, require_br: bool) -> Result<()> {
    let base = directory_url(base)?;
    // The standalone verifier may only have an exported directory. Either
    // member of the standard loader pair means both must be present.
    let split = dir.join(ADAPTER).try_exists()? || dir.join(APPLICATION).try_exists()?;
    let names = modules(dir, split)?;
    // Keep the wire headers and body even if a transitive dependency enables
    // a reqwest compression feature. A redirect could hide a bad release URL.
    let client = Client::builder()
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .redirect(redirect::Policy::none())
        .build()?;
    let mut failures = 0;
    for &name in names {
        let url = base.join(name)?;
        let expected = module_bytes(&dir.join(name))?;
        println!("{url}");
        let mut varied = true;
        let mut compressed = false;
        // Repeat identity after the compressed requests to catch a cache
        // returning compressed bytes to a client that cannot use them.
        for offer in ["identity", "gzip", "br, gzip", "br;q=0, gzip", "identity"] {
            match fetch(&client, &url, offer, &expected) {
                Ok((coding, encoded, varies)) => {
                    println!(
                        "    {offer:<14} -> {coding:<8} {encoded} body bytes, {} decoded bytes",
                        expected.len()
                    );
                    varied &= varies;
                    compressed |= coding != "identity";
                    if offer != "identity" && coding == "identity" {
                        failures += 1;
                        eprintln!("    {name}: correct bytes but no compression for {offer}. Configure content negotiation on the host.");
                    } else if offer == "br, gzip" && coding == "gzip" {
                        eprintln!("    {name}: gzip fallback. Brotli was offered but not served.");
                        if require_br {
                            failures += 1;
                        }
                    }
                }
                Err(error) => {
                    failures += 1;
                    eprintln!("    {name} ({offer}): {error:#}");
                }
            }
        }
        if compressed && !varied {
            failures += 1;
            eprintln!("    {name}: negotiated responses must all include Vary: Accept-Encoding, including identity.");
        }
    }
    ensure!(failures == 0, "{failures} Web delivery check(s) failed");
    Ok(())
}

fn fetch(client: &Client, url: &Url, offer: &str, expected: &[u8]) -> Result<(String, u64, bool)> {
    let response = client
        .get(url.clone())
        // Bound the whole request, including a slowly streaming body.
        .timeout(Duration::from_secs(60))
        .header(ACCEPT_ENCODING, offer)
        .send()?;
    ensure!(
        response.status() == StatusCode::OK,
        "Expected HTTP 200, received {}",
        response.status()
    );
    let headers = response.headers();
    let mut types = headers.get_all(CONTENT_TYPE).iter();
    let mime = types.next().and_then(|h| h.to_str().ok()).unwrap_or("");
    ensure!(
        types.next().is_none() && mime.eq_ignore_ascii_case("application/wasm"),
        "Expected Content-Type application/wasm, got {mime:?}"
    );
    let mut encodings = headers.get_all(CONTENT_ENCODING).iter();
    let coding = match encodings.next() {
        None => "identity".to_owned(),
        Some(header) => header.to_str()?.trim().to_ascii_lowercase(),
    };
    ensure!(
        encodings.next().is_none(),
        "Multiple Content-Encoding headers"
    );
    let acceptable = match coding.as_str() {
        "identity" => true,
        "gzip" => offer != "identity",
        "br" => offer == "br, gzip",
        _ => false,
    };
    ensure!(
        acceptable,
        "Unacceptable Content-Encoding {coding:?} for {offer}"
    );
    let varies = headers
        .get_all(VARY)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(','))
        .any(|v| v.trim().eq_ignore_ascii_case("accept-encoding"));

    // Count body bytes even with chunked transfer. Decoding is bounded by the
    // local module size, independent of any Content-Length from the host.
    // Leave room for codec overhead on small modules. Empty gzip members
    // could otherwise consume unlimited input without producing any output.
    let limit = 2 * expected.len() as u64 + 65536 + 1;
    let mut body = response.take(limit);
    check_bytes(&mut body, &coding, expected)
        .wrap_err_with(|| format!("Truncated or invalid module served as {coding}"))?;
    ensure!(body.limit() > 0, "Encoded body exceeds the transfer limit");
    Ok((coding, limit - body.limit(), varies))
}
