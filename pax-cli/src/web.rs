//! Packaging and checking are separate operations. Only the latter contacts a host.
#[cfg(test)]
mod tests;
mod verify;

use clap::{App, AppSettings, Arg, ArgMatches};
use color_eyre::eyre::{ensure, Result, WrapErr};
use flate2::{read::MultiGzDecoder, write::GzEncoder, Compression};
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tempfile::NamedTempFile;

const BOOTSTRAP: &str = "pax-cartridge_bg.wasm";
const APPLICATION: &str = "split_application.wasm";
const ADAPTER: &str = "__wasm_split.js";

pub fn command() -> App<'static, 'static> {
    App::new("web")
        .about("Check Web release delivery")
        .setting(AppSettings::SubcommandRequiredElseHelp)
        .subcommand(
            App::new("verify")
                .about("GET each Wasm module in multiple encodings and compare it with a local release")
                .arg(Arg::with_name("dir").long("dir").required(true).value_name("DIR")
                    .help("Local release directory containing the original .wasm files"))
                .arg(Arg::with_name("base-url").long("base-url").required(true).value_name("URL")
                    .help("Final HTTP(S) directory containing the modules, including any release prefix"))
                .arg(Arg::with_name("require-br").long("require-br")
                    .help("Require Brotli when the browser accepts both Brotli and gzip")),
        )
}

pub fn handle(args: &ArgMatches<'_>) -> Result<()> {
    let args = args.subcommand_matches("verify").unwrap();
    verify::run(
        Path::new(args.value_of_os("dir").unwrap()),
        args.value_of("base-url").unwrap(),
        args.is_present("require-br"),
    )
}

fn modules(dir: &Path, split: bool) -> Result<&'static [&'static str]> {
    for name in [BOOTSTRAP, ADAPTER, APPLICATION] {
        let path = dir.join(name);
        if name != BOOTSTRAP && !split {
            ensure!(
                !path.try_exists()?,
                "Unexpected split loader file in a single-module build: {}",
                path.display()
            );
            continue;
        }
        let meta = path
            .symlink_metadata()
            .wrap_err_with(|| format!("Missing release file {}", path.display()))?;
        ensure!(
            meta.is_file(),
            "Expected a regular file at {}",
            path.display()
        );
    }
    Ok(if split {
        &[BOOTSTRAP, APPLICATION]
    } else {
        &[BOOTSTRAP]
    })
}

fn module_bytes(path: &Path) -> Result<Vec<u8>> {
    let bytes = fs::read(path).wrap_err_with(|| format!("Reading {}", path.display()))?;
    ensure!(
        bytes.starts_with(b"\0asm\x01\0\0\0"),
        "Invalid Wasm header in {}",
        path.display()
    );
    Ok(bytes)
}

// Read through the end of the stream, including any checksum, but never
// allocate a response-sized buffer or expand beyond the expected size + 1.
fn compare(mut decoded: impl Read, expected: &[u8]) -> Result<()> {
    let mut buf = [0; 16384];
    for chunk in expected.chunks(buf.len()) {
        decoded
            .read_exact(&mut buf[..chunk.len()])
            .wrap_err("Truncated or invalid module")?;
        ensure!(
            chunk == &buf[..chunk.len()],
            "Decoded bytes differ from the local module"
        );
    }
    ensure!(
        decoded.read(&mut buf[..1])? == 0,
        "Decoded body exceeds the local module size"
    );
    Ok(())
}

fn check_bytes(mut input: impl Read, coding: &str, expected: &[u8]) -> Result<()> {
    match coding {
        "identity" => compare(input, expected),
        "gzip" => compare(MultiGzDecoder::new(input), expected),
        "br" => {
            use brotli_decompressor::{BrotliDecoderParameter, Decompressor};
            let mut decoded = Decompressor::new(&mut input, 16384);
            // HTTP br uses RFC 7932. The Rust decoder also accepts a
            // large-window extension by default that browsers may reject.
            ensure!(
                decoded.set_parameter(BrotliDecoderParameter::BROTLI_DECODER_PARAM_LARGE_WINDOW, 0),
                "Could not configure Brotli decoding"
            );
            compare(&mut decoded, expected)?;
            // The Brotli reader reports buffered trailing data on the next read.
            ensure!(decoded.read(&mut [0])? == 0, "Trailing Brotli data");
            drop(decoded);
            ensure!(input.read(&mut [0])? == 0, "Trailing Brotli data");
            Ok(())
        }
        _ => color_eyre::eyre::bail!("Unsupported Content-Encoding {coding:?}"),
    }
}

fn encode(dir: &Path, coding: &str, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut file = builder.tempfile_in(dir)?;
    match coding {
        "gzip" => {
            let mut gz = GzEncoder::new(&mut file, Compression::new(6));
            gz.write_all(bytes)?;
            gz.finish()?;
        }
        "br" => {
            let params = brotli::enc::BrotliEncoderParams {
                quality: 10,
                lgwin: 22,
                ..Default::default()
            };
            brotli::BrotliCompress(&mut &bytes[..], &mut file, &params)?;
        }
        _ => unreachable!(),
    }
    file.rewind()?;
    check_bytes(&mut file, coding, bytes)?;
    Ok(file)
}

pub fn precompress(dir: &Path, split: bool) -> Result<()> {
    let start = Instant::now();
    let mut staged = Vec::new();
    let mut reports = Vec::new();
    for &name in modules(dir, split)? {
        let before = Instant::now();
        let bytes = module_bytes(&dir.join(name))?;
        let mut sizes = Vec::new();
        for (suffix, coding) in [("gz", "gzip"), ("br", "br")] {
            let path = dir.join(format!("{name}.{suffix}"));
            ensure!(
                !path.try_exists()?,
                "Refusing to replace existing file {}",
                path.display()
            );
            let file = encode(dir, coding, &bytes)
                .wrap_err_with(|| format!("Preparing {}", path.display()))?;
            sizes.push(file.as_file().metadata()?.len());
            staged.push((path, file));
        }
        reports.push(format!(
            "{name}: {} raw / {} gzip / {} br bytes ({:.2?})",
            bytes.len(),
            sizes[0],
            sizes[1],
            before.elapsed()
        ));
    }
    install(staged)?;
    println!("Precompressed Wasm files ({:.2?})", start.elapsed());
    for report in reports {
        println!("    {report}");
    }
    println!(
        "Configure HTTP content negotiation on your host, then run pax-cli web verify --help."
    );
    Ok(())
}

fn install(staged: Vec<(PathBuf, NamedTempFile)>) -> Result<()> {
    // A custom interface or public/ can own a companion name. Even if a
    // collision happens during installation, undo only our own additions.
    let mut installed: Vec<PathBuf> = Vec::new();
    for (path, file) in staged {
        if let Err(err) = file.persist_noclobber(&path) {
            for added in installed {
                if let Err(error) = fs::remove_file(&added) {
                    eprintln!("Could not roll back {}: {error}", added.display());
                }
            }
            return Err(err.error).wrap_err_with(|| format!("Installing {}", path.display()));
        }
        installed.push(path);
    }
    Ok(())
}
