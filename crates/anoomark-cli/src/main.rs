// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 ANOO Intelligence, LLC

//! `anoomark` command-line tool.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

use anoomark_core::{Data, Template};
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

/// Open-source label control plane: templates in, printer-ready labels out.
#[derive(Parser)]
#[command(name = "anoomark", version, about)]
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
        /// Output SVG file.
        #[arg(short, long, default_value = "label.svg")]
        out: PathBuf,
    },
    /// Report ZPL commands the previewer does not understand or approximates.
    Lint {
        /// ZPL file, or `-` for stdin.
        zpl: PathBuf,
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

fn read_input(p: &PathBuf) -> Result<String> {
    if p.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))
    }
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Compile {
            template,
            data,
            sets,
            dpi,
            out,
        } => {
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
            let label = anoomark_zpl::render(&read_input(&zpl)?, dpi);
            for w in &label.warnings {
                eprintln!("warning: {} at byte {}: {}", w.command, w.offset, w.message);
            }
            std::fs::write(&out, label.to_svg())
                .with_context(|| format!("writing {}", out.display()))?;
            eprintln!("wrote {} ({} shapes)", out.display(), label.shapes.len());
        }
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
