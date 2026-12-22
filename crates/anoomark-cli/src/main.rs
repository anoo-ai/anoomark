// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! `anoomark` command-line tool.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

mod mcp;
mod png;

use anoomark_core::{Data, Template};
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

/// Shown under `--help`.
const NOTICE: &str = "\
AnooMark comes with ABSOLUTELY NO WARRANTY, to the extent permitted by law.
Pre-release software: test it on your own printers before you rely on it.
Free software under the GNU AGPL v3; source: https://github.com/anoo-ai/anoomark";

/// Open-source label control plane: templates in, printer-ready labels out.
#[derive(Parser)]
#[command(name = "anoomark", version, about, after_help = NOTICE)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Compile a JSON label template plus data into ZPL.
    Compile {
        /// Template file (JSON).
        template: PathBuf,
        /// Data file: a JSON object of field values.
        #[arg(short, long)]
        data: Option<PathBuf>,
        /// Field value, repeatable: --set sku=A-100
        #[arg(long = "set", value_name = "FIELD=VALUE")]
        sets: Vec<String>,
        /// Printer resolution in dots per inch.
        #[arg(long, default_value_t = 203)]
        dpi: u32,
        /// Output file (default: stdout).
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Render ZPL to an SVG preview, no printer needed.
    Preview {
        /// ZPL file, or `-` for stdin.
        zpl: PathBuf,
        /// Printer resolution in dots per inch.
        #[arg(long, default_value_t = 203)]
        dpi: u32,
        /// Output file: SVG, or PNG when it ends in `.png` (one pixel per dot).
        #[arg(short, long, default_value = "label.svg")]
        out: PathBuf,
    },
    /// Import an existing ZPL label (printed to file by BarTender, NiceLabel,
    /// Loftware, D365 or any other system) as an AnooMark JSON template.
    /// `^FN` variable fields become placeholders; anything not imported is
    /// listed as a warning.
    Import {
        /// ZPL file, or `-` for stdin.
        zpl: PathBuf,
        /// Resolution the ZPL was written for, in dots per inch.
        #[arg(long, default_value_t = 203)]
        dpi: u32,
        /// Template name (default: the file name).
        #[arg(long)]
        name: Option<String>,
        /// Output template file (default: stdout). An existing file is not
        /// replaced without `--force`.
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Replace an existing output file, keeping the old one as `.bak`.
        #[arg(long, requires = "out")]
        force: bool,
    },
    /// Report ZPL commands the previewer does not understand or approximates.
    Lint {
        /// ZPL file, or `-` for stdin.
        zpl: PathBuf,
    },
    /// Preflight check before printing: read back every barcode and compare
    /// it with its data, check quiet zones, label edges, bar widths and GS1
    /// data. Exits with status 1 when the label has errors.
    ///
    /// Input: ZPL, or a JSON template with `--data`/`--set` values.
    Check {
        /// ZPL or template file, or `-` for ZPL on stdin.
        file: PathBuf,
        /// Data file for a template: a JSON object of field values.
        #[arg(short, long)]
        data: Option<PathBuf>,
        /// Field value for a template, repeatable: --set sku=A-100
        #[arg(long = "set", value_name = "FIELD=VALUE")]
        sets: Vec<String>,
        /// Printer resolution in dots per inch.
        #[arg(long, default_value_t = 203)]
        dpi: u32,
        /// Print the report as JSON (for programs and AI agents).
        #[arg(long)]
        json: bool,
    },
    /// Run a Model Context Protocol (MCP) server on stdio, so AI assistants
    /// and agents can preview, check, import and compile labels. Read-only:
    /// it never prints, stores or fetches anything.
    Mcp,
    /// Run a printer emulator: accept ZPL on a raw TCP port and save each
    /// label as .zpl and a .svg preview. No hardware needed for demos and tests.
    Emulate {
        /// Address to listen on.
        #[arg(long, default_value = "127.0.0.1:9100")]
        listen: String,
        /// Directory for received labels.
        #[arg(short, long, default_value = "printed")]
        out: PathBuf,
        /// Emulated printer resolution in dots per inch.
        #[arg(long, default_value_t = 203)]
        dpi: u32,
        /// Simulate a fault, to test how the agent holds jobs. Like a Zebra
        /// printer, the emulator does not answer `~HS` status requests in
        /// paper-out, head-open or ribbon-out, and reports `paused`.
        #[arg(long)]
        fault: Option<Fault>,
    },
    /// Dynamics 365 connector tools.
    #[command(subcommand)]
    D365(D365Cmd),
    /// Check GS1 data and convert it between an element string, barcode
    /// data and a GS1 Digital Link URI.
    ///
    /// Input: `(01)09520123456788(21)12345`, a Digital Link URI, or
    /// unbracketed barcode data.
    Gs1 {
        /// The GS1 data.
        input: String,
        /// Domain (and optional path prefix) for the Digital Link URI.
        #[arg(long, default_value = "https://id.gs1.org")]
        base: String,
    },
    /// Build or read a MIL-STD-130 Unique Item Identifier (UII).
    ///
    /// Read: pass a scanned mark, e.g.
    /// `'[)><RS>06<GS>17V1HLD9<GS>1PABCDE<GS>S000001<RS><EOT>'`.
    /// Build: pass `--cage` (or `--duns`, `--dodaac`), `--serial` and, for
    /// construct 2, `--part`.
    Uii {
        /// A scanned ISO/IEC 15434 mark (`<RS>`, `<GS>`, `<EOT>` as text or real characters).
        mark: Option<String>,
        /// CAGE or NCAGE code (issuing agency D).
        #[arg(long, conflicts_with_all = ["duns", "dodaac"])]
        cage: Option<String>,
        /// DUNS number (issuing agency UN).
        #[arg(long, conflicts_with = "dodaac")]
        duns: Option<String>,
        /// DoDAAC (issuing agency LD).
        #[arg(long)]
        dodaac: Option<String>,
        /// Original part, lot or batch number (construct 2).
        #[arg(long)]
        part: Option<String>,
        /// Serial number.
        #[arg(long)]
        serial: Option<String>,
        /// Module size in dots for the ZPL Data Matrix.
        #[arg(long, default_value_t = 8)]
        module: u8,
    },
    /// Send ZPL to a network printer's raw port (usually 9100).
    Send {
        /// ZPL file, or `-` for stdin.
        zpl: PathBuf,
        /// Printer address, e.g. 192.168.1.50:9100
        #[arg(long)]
        printer: String,
    },
}

#[derive(Subcommand)]
enum D365Cmd {
    /// Send a request exactly as D365's external label service would,
    /// substituting $label.printer$, $label.body$, $label.body:base64$ and
    /// layout fields. Use it to test an agent without a D365 environment.
    Simulate {
        /// Agent URL, e.g. http://127.0.0.1:8080/v1/connectors/d365/print
        #[arg(long)]
        url: String,
        /// Label print service printer name.
        #[arg(long)]
        printer: String,
        /// Label layout file (ZPL, or a JSON fragment for variable layouts).
        #[arg(long)]
        layout: PathBuf,
        /// Layout field value, repeatable: --field LicensePlateId=LP0001
        #[arg(long = "field", value_name = "NAME=VALUE")]
        fields: Vec<String>,
        /// Operation body template. Defaults to the recommended envelope for
        /// the layout type (ZPL or variables).
        #[arg(long)]
        operation: Option<PathBuf>,
        /// Environment variable holding the secret for `Authorization: Bearer`.
        #[arg(long, default_value = "ANOOMARK_SECRET")]
        secret_env: String,
        /// Print the request instead of sending it.
        #[arg(long)]
        dry_run: bool,
    },
}

/// Faults the emulator can report to `~HS`.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Fault {
    PaperOut,
    HeadOpen,
    RibbonOut,
    Paused,
}

/// A `~HS` host status reply (three STX/ETX framed strings, as in Zebra's
/// public ZPL II guide) for a ready printer, or one with `fault`.
fn host_status(fault: Option<Fault>, dpi: u32) -> String {
    let f = |x: Fault| u8::from(matches!(fault, Some(y) if y as u8 == x as u8));
    format!(
        "030,{},{},{:04},000,0,0,0,000,0,0,0
001,0,{},{},{},2,6,0,00000000,1,000
1234,0
",
        f(Fault::PaperOut),
        f(Fault::Paused),
        dpi * 6,
        f(Fault::HeadOpen),
        f(Fault::RibbonOut),
        f(Fault::RibbonOut), // ribbon out only matters in thermal transfer mode
    )
}

fn emulate(listen: &str, out: &std::path::Path, dpi: u32, fault: Option<Fault>) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let listener =
        std::net::TcpListener::bind(listen).with_context(|| format!("binding {listen}"))?;
    eprintln!(
        "printer emulator listening on {} ({dpi} dpi), saving to {}\nEMULATED: no label is printed on paper. A real printer can differ; test on yours before relying on it.",
        listener.local_addr()?,
        out.display()
    );
    // Continue numbering after labels already in `out`, so a restarted
    // emulator never overwrites earlier labels.
    let mut n = std::fs::read_dir(out)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|name| {
            name.strip_prefix("label-")?
                .strip_suffix(".zpl")?
                .parse::<u64>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    for conn in listener.incoming() {
        let mut conn = match conn {
            Ok(c) => c,
            Err(e) => {
                eprintln!("accept failed: {e}");
                continue;
            }
        };
        let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
        let mut buf = Vec::new();
        let mut answered = 0;
        let mut chunk = [0u8; 8192];
        loop {
            match conn.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) => {
                    eprintln!("read failed: {e}");
                    break;
                }
            }
            // Answer each ~HS status request as it arrives.
            let asked = buf.windows(3).filter(|w| w == b"~HS").count();
            // Like a Zebra, stay silent in media out, ribbon out and head open.
            let silent = matches!(
                fault,
                Some(Fault::PaperOut | Fault::HeadOpen | Fault::RibbonOut)
            );
            while answered < asked && !silent {
                use std::io::Write;
                let _ = conn.write_all(host_status(fault, dpi).as_bytes());
                answered += 1;
            }
        }
        let text = String::from_utf8_lossy(&buf);
        for label in text.split_inclusive("^XZ").filter(|l| l.contains("^XA")) {
            n += 1;
            let stem = out.join(format!("label-{n:05}"));
            std::fs::write(stem.with_extension("zpl"), label)?;
            let rendered = anoomark_zpl::render(label, dpi);
            std::fs::write(stem.with_extension("svg"), rendered.to_svg())?;
            eprintln!(
                "printed label {n} -> {}.svg ({} warnings)",
                stem.display(),
                rendered.warnings.len()
            );
        }
    }
    Ok(())
}

fn read_input(p: &PathBuf) -> Result<String> {
    if p.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))
    }
}

/// Stop before `-o` overwrites a file the command reads, which would
/// destroy the user's label.
fn refuse_input_as_output(out: &Path, inputs: &[&PathBuf]) -> Result<()> {
    let Ok(target) = out.canonicalize() else {
        return Ok(()); // does not exist yet
    };
    for i in inputs {
        if i.canonicalize().is_ok_and(|p| p == target) {
            bail!(
                "{} is the input file; choose another output file",
                out.display()
            );
        }
    }
    Ok(())
}

/// Write an imported template. An existing file, which may have been edited
/// by hand since, is kept: without `force` it is not touched, with it the
/// old content goes to the first free `.bak` name, which is returned.
fn write_template(out: &Path, json: &str, force: bool) -> Result<Option<PathBuf>> {
    let mut kept = None;
    if out.is_file() {
        if !force {
            bail!(
                "{} already exists; choose another file, or --force to replace it (the old one is kept as .bak)",
                out.display()
            );
        }
        let backup = (1..)
            .map(|n| {
                let mut name = out.as_os_str().to_os_string();
                name.push(if n == 1 {
                    ".bak".to_string()
                } else {
                    format!(".bak{n}")
                });
                PathBuf::from(name)
            })
            .find(|p| !p.exists())
            .context("no free backup name")?;
        std::fs::copy(out, &backup).with_context(|| format!("writing {}", backup.display()))?;
        kept = Some(backup);
    }
    std::fs::write(out, json).with_context(|| format!("writing {}", out.display()))?;
    Ok(kept)
}

fn main() -> Result<()> {
    // HTTPS for `d365 simulate` and other calls: rustls with the ring provider.
    // ring is deprecated in rustls only for lacking post-quantum key exchange;
    // it keeps every target (static musl, armv7, Windows) free of a C/CMake
    // toolchain, which aws-lc-rs needs.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    match Cli::parse().cmd {
        Cmd::Compile {
            template,
            data,
            sets,
            dpi,
            out,
        } => {
            if let Some(p) = &out {
                let inputs: Vec<&PathBuf> = std::iter::once(&template).chain(&data).collect();
                refuse_input_as_output(p, &inputs)?;
            }
            let t = Template::from_json(&read_input(&template)?)?;
            let mut values: Data = match data {
                Some(p) => serde_json::from_str(&read_input(&p)?)
                    .context("data must be a JSON object of strings")?,
                None => Data::new(),
            };
            for s in sets {
                let (k, v) = s.split_once('=').context("--set expects FIELD=VALUE")?;
                values.insert(k.to_string(), v.to_string());
            }
            let zpl = t.compile_zpl(&values, dpi)?;
            match out {
                Some(p) => {
                    std::fs::write(&p, zpl).with_context(|| format!("writing {}", p.display()))?
                }
                None => print!("{zpl}"),
            }
        }
        Cmd::Preview { zpl, dpi, out } => {
            refuse_input_as_output(&out, &[&zpl])?;
            let label = anoomark_zpl::render(&read_input(&zpl)?, dpi);
            for w in &label.warnings {
                eprintln!("warning: {} at byte {}: {}", w.command, w.offset, w.message);
            }
            let svg = label.to_svg();
            let bytes = if out
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                png::svg_to_png(&svg, (label.width, label.height), 1.0)
                    .map_err(anyhow::Error::msg)?
            } else {
                svg.into_bytes()
            };
            std::fs::write(&out, bytes).with_context(|| format!("writing {}", out.display()))?;
            eprintln!("wrote {} ({} shapes)", out.display(), label.shapes.len());
        }
        Cmd::Import {
            zpl,
            dpi,
            name,
            out,
            force,
        } => {
            if let Some(p) = &out {
                refuse_input_as_output(p, &[&zpl])?;
            }
            let name = name.unwrap_or_else(|| {
                zpl.file_stem()
                    .map_or("imported".into(), |s| s.to_string_lossy().into_owned())
            });
            let imp = anoomark_core::import_zpl(&read_input(&zpl)?, dpi, &name);
            for w in &imp.warnings {
                eprintln!("warning: {w}");
            }
            let json = serde_json::to_string_pretty(&imp.template)?
                + "
";
            match out {
                Some(p) => {
                    if let Some(old) = write_template(&p, &json, force)? {
                        eprintln!("kept the previous file as {}", old.display());
                    }
                    eprintln!(
                        "wrote {} ({} elements, {} fields, {} warnings)",
                        p.display(),
                        imp.template.elements.len(),
                        imp.template.fields.len(),
                        imp.warnings.len()
                    );
                }
                None => print!("{json}"),
            }
        }
        Cmd::Check {
            file,
            data,
            sets,
            dpi,
            json,
        } => {
            let input = read_input(&file)?;
            let zpl = if input.trim_start().starts_with('{') {
                let t = Template::from_json(&input)?;
                let mut values: Data = match data {
                    Some(p) => serde_json::from_str(&read_input(&p)?)
                        .context("data must be a JSON object of strings")?,
                    None => Data::new(),
                };
                for s in sets {
                    let (k, v) = s.split_once('=').context("--set expects FIELD=VALUE")?;
                    values.insert(k.to_string(), v.to_string());
                }
                t.compile_zpl(&values, dpi)?
            } else {
                input
            };
            let report = anoomark_check::check_zpl(&zpl, dpi);
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", report.to_text());
            }
            if !report.passed() {
                std::process::exit(1);
            }
        }
        Cmd::Mcp => mcp::serve()?,
        Cmd::Lint { zpl } => {
            let label = anoomark_zpl::render(&read_input(&zpl)?, 203);
            for w in &label.warnings {
                println!("{}: byte {}: {}", w.command, w.offset, w.message);
            }
            if !label.warnings.is_empty() {
                bail!("{} warning(s)", label.warnings.len());
            }
            println!("ok");
        }
        Cmd::Emulate {
            listen,
            out,
            dpi,
            fault,
        } => emulate(&listen, &out, dpi, fault)?,
        Cmd::D365(D365Cmd::Simulate {
            url,
            printer,
            layout,
            fields,
            operation,
            secret_env,
            dry_run,
        }) => {
            let layout = read_input(&layout)?;
            let operation_body = match operation {
                Some(p) => read_input(&p)?,
                None if layout.contains("^XA") => anoomark_d365::ZPL_OPERATION_BODY.to_string(),
                None => anoomark_d365::VARIABLES_OPERATION_BODY.to_string(),
            };
            let mut map = std::collections::BTreeMap::new();
            for f in fields {
                let (k, v) = f.split_once('=').context("--field expects NAME=VALUE")?;
                map.insert(k.to_string(), v.to_string());
            }
            let secret = std::env::var(&secret_env).unwrap_or_default();
            let body = anoomark_d365::simulate(&anoomark_d365::Simulation {
                operation_body,
                layout,
                fields: map,
                printer,
                secret: secret.clone(),
            });
            if dry_run {
                println!("POST {url}\nAuthorization: Bearer ***\nContent-Type: application/json\n\n{body}");
                return Ok(());
            }
            let mut req = ureq::post(&url).header("Content-Type", "application/json");
            if !secret.is_empty() {
                req = req.header("Authorization", &format!("Bearer {secret}"));
            }
            let resp = req
                .config()
                .http_status_as_error(false)
                .build()
                .send(&body)?;
            let status = resp.status();
            let text = resp.into_body().read_to_string()?;
            println!("HTTP {status}: {text}");
            // D365 treats only HTTP 200 as success.
            if status != 200 {
                bail!("D365 would log this request as failed");
            }
        }
        Cmd::Gs1 { input, base } => {
            let m = anoomark_gs1::Message::parse(&input)?;
            println!("valid:          yes");
            for e in m.elements() {
                let title = anoomark_gs1::lookup(&e.ai).map_or("", |i| i.title.as_str());
                println!("  {:<7} {:<20} {}", format!("({})", e.ai), title, e.value);
            }
            println!("element string: {}", m.to_bracketed());
            println!(
                "barcode data:   {}",
                m.to_barcode_data().replace(anoomark_gs1::GS, "<GS>")
            );
            match m.to_digital_link(&base) {
                Ok(uri) => println!("digital link:   {uri}"),
                Err(e) => println!("digital link:   not possible ({e})"),
            }
            for (ai, check) in m.unchecked() {
                println!("note: ({ai}) content check '{check}' not implemented, not verified");
            }
        }
        Cmd::Uii {
            mark,
            cage,
            duns,
            dodaac,
            part,
            serial,
            module,
        } => {
            use anoomark_uii::{visible, Enterprise, Format, Mark, Uii};
            let uii = if let Some(mark) = mark {
                let m = Mark::parse(&mark)?;
                for e in m.elements() {
                    println!("  {:<5} {}", e.qualifier, e.value);
                }
                for e in m.unused() {
                    println!(
                        "note: {} is not part of the UII and was not checked",
                        e.qualifier
                    );
                }
                m.uii()?
            } else {
                let ent = match (cage, duns, dodaac) {
                    (Some(c), _, _) => Enterprise::cage(&c)?,
                    (_, Some(d), _) => Enterprise::duns(&d)?,
                    (_, _, Some(d)) => Enterprise::dodaac(&d)?,
                    _ => bail!("give a scanned mark, or --cage, --duns or --dodaac with --serial"),
                };
                let serial = serial.context("--serial is required to build a UII")?;
                match part {
                    Some(p) => Uii::construct2(ent, &p, &serial)?,
                    None => Uii::construct1(ent, &serial)?,
                }
            };
            println!("uii:            {uii}");
            match uii.construct() {
                Some(c) => println!(
                    "construct:      {}",
                    if c == anoomark_uii::Construct::One {
                        1
                    } else {
                        2
                    }
                ),
                None => println!("construct:      not stated in the mark"),
            }
            let formats: &[(&str, Format)] = if uii.iac() != anoomark_uii::Iac::Gs1 {
                &[
                    ("format 06:", Format::DataIdentifiers),
                    ("format 12:", Format::TextElements),
                ]
            } else {
                &[("format 05:", Format::Gs1)]
            };
            for (name, f) in formats {
                println!("{name:<15} {}", visible(&uii.to_message(*f)));
            }
            println!("zpl:            {}", uii.to_zpl(formats[0].1, module));
        }
        Cmd::Send { zpl, printer } => {
            let body = read_input(&zpl)?;
            let addr = printer
                .to_socket_addrs()?
                .next()
                .with_context(|| format!("cannot resolve {printer}"))?;
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
                .with_context(|| format!("connecting to {addr}"))?;
            s.write_all(body.as_bytes())?;
            s.flush()?;
            eprintln!("sent {} bytes to {addr}", body.len());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anoomark_zpl::status::parse_host_status;

    #[test]
    fn an_edited_template_is_never_lost() {
        let dir = std::env::temp_dir().join(format!("anoomark-cli-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.json");
        let read = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!(write_template(&p, "edited", false).unwrap(), None);
        assert!(write_template(&p, "new", false).is_err());
        assert_eq!(read(&p), "edited");
        let first = write_template(&p, "new", true).unwrap().unwrap();
        let second = write_template(&p, "newer", true).unwrap().unwrap();
        assert_eq!(
            (read(&first), read(&second)),
            ("edited".into(), "new".into())
        );
        assert_eq!(read(&p), "newer");
        assert!(refuse_input_as_output(&dir.join(".").join("t.json"), &[&p]).is_err());
        assert!(refuse_input_as_output(&dir.join("other.json"), &[&p]).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn emulated_host_status_parses() {
        let ready = parse_host_status(host_status(None, 203).as_bytes()).unwrap();
        assert!(ready.is_ready());
        for (fault, problem) in [
            (Fault::PaperOut, "paper out"),
            (Fault::HeadOpen, "head open"),
            (Fault::RibbonOut, "ribbon out"),
            (Fault::Paused, "paused"),
        ] {
            let st = parse_host_status(host_status(Some(fault), 203).as_bytes()).unwrap();
            assert_eq!(st.problems(), vec![problem]);
        }
    }
}
