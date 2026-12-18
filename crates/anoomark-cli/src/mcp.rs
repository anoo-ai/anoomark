// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 ANOO Intelligence, LLC

//! `anoomark mcp`: a Model Context Protocol server on stdio, so AI
//! assistants and agents can preview, check, import and compile labels.
//!
//! The server speaks both protocol eras: the stateless 2026-07-28 revision
//! (per-request `_meta`, `server/discover`) and the earlier revisions that
//! open with `initialize` (2024-11-05 to 2025-11-25). It reads one JSON-RPC
//! message per line on stdin and writes one per line on stdout; logs go to
//! stderr. Every tool is a pure function of its arguments: no files, no
//! network, no printers, so an AI cannot print or change anything through it.

use std::io::{BufRead, Read, Write};

use anoomark_core::{Data, Template};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};

/// Newest first. The first is the stateless (modern) revision.
const MODERN: &[&str] = &["2026-07-28"];
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Largest input a tool accepts (ZPL, template or data), in bytes.
const MAX_INPUT: usize = 4 * 1024 * 1024;
/// Largest JSON-RPC line read from stdin.
const MAX_LINE: usize = 8 * 1024 * 1024;

const INSTRUCTIONS: &str = "AnooMark label tools. Typical loop: import_zpl turns a label \
other software prints (ZPL) into an AnooMark template; compile_template fills it with data \
and produces ZPL for a 203, 300 or 600 dpi printer; check_label is the preflight check \
(every barcode read back and compared with its data, quiet zones, label edges, bar widths, \
GS1 data) and must pass (no errors) before a label is offered for approval; preview_label \
returns a PNG image of the label to compare with the original. Fix what check_label reports, \
then check again. The label_engineer prompt has the full playbook for turning a photo, PDF \
or ZPL into a checked template. These tools never print or store anything.";

/// The AI label engineer playbook, offered as the `label_engineer` prompt.
const PLAYBOOK: &str = include_str!("label_engineer.md");

fn prompts() -> Value {
    json!([{
        "name": "label_engineer",
        "title": "AI label engineer",
        "description": "Turn a photo, PDF or ZPL of an existing label into an AnooMark template that passes the preflight check, ready for a person to approve.",
        "arguments": [{
            "name": "source",
            "description": "What to work on, e.g. 'the attached photo of our pallet label, 203 dpi'.",
            "required": false
        }]
    }])
}

fn get_prompt(params: &Value) -> Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if name != "label_engineer" {
        return Err(format!("unknown prompt: {name}"));
    }
    let mut text = PLAYBOOK.to_string();
    if let Some(src) = params
        .get("arguments")
        .and_then(|a| a.get("source"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        text.push_str("\n## Your task\n\n");
        text.push_str(src);
        text.push('\n');
    }
    Ok(json!({
        "description": "AI label engineer playbook",
        "messages": [{"role": "user", "content": {"type": "text", "text": text}}]
    }))
}

fn server_info() -> Value {
    json!({"name": "anoomark", "title": "AnooMark", "version": env!("CARGO_PKG_VERSION")})
}

/// Run the server until stdin closes.
pub fn serve() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    let mut reader = stdin.lock();
    let mut line = String::new();
    eprintln!("anoomark MCP server {} on stdio", env!("CARGO_PKG_VERSION"));
    loop {
        line.clear();
        let n = Read::by_ref(&mut reader)
            .take(MAX_LINE as u64 + 1)
            .read_line(&mut line)?;
        if n == 0 {
            return Ok(());
        }
        let reply = if line.len() > MAX_LINE {
            // Skip the rest of the oversized line.
            let mut rest = Vec::new();
            reader.read_until(b'\n', &mut rest)?;
            Some(error(Value::Null, -32600, "message too large", None))
        } else if line.trim().is_empty() {
            None
        } else {
            handle(&line)
        };
        if let Some(r) = reply {
            writeln!(stdout, "{r}")?;
            stdout.flush()?;
        }
    }
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> String {
    let mut e = json!({"code": code, "message": message});
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": e}).to_string()
}

fn ok(id: Value, mut result: Value) -> String {
    if let Value::Object(m) = &mut result {
        m.insert("resultType".into(), json!("complete"));
        let meta = m.entry("_meta").or_insert_with(|| json!({}));
        meta["io.modelcontextprotocol/serverInfo"] = server_info();
    }
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// Handle one JSON-RPC message; `None` for notifications.
pub fn handle(line: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(error(
                Value::Null,
                -32700,
                &format!("parse error: {e}"),
                None,
            ))
        }
    };
    let Some(obj) = msg.as_object() else {
        return Some(error(
            Value::Null,
            -32600,
            "expected one JSON-RPC object per line",
            None,
        ));
    };
    let method = obj.get("method").and_then(Value::as_str);
    let id = obj.get("id").cloned();
    let (Some(method), Some(id)) = (method, id) else {
        // Notifications (no id) and responses get no reply.
        return None;
    };
    if id.is_null() {
        return Some(error(Value::Null, -32600, "id must not be null", None));
    }
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
    let meta = params.get("_meta");

    // Modern requests carry their protocol version on every request.
    if let Some(v) = meta.and_then(|m| m.get("io.modelcontextprotocol/protocolVersion")) {
        let v = v.as_str().unwrap_or_default();
        if !MODERN.contains(&v) && !LEGACY.contains(&v) {
            let supported: Vec<&str> = MODERN.iter().chain(LEGACY).copied().collect();
            return Some(error(
                id,
                -32022,
                "Unsupported protocol version",
                Some(json!({"supported": supported, "requested": v})),
            ));
        }
        if MODERN.contains(&v)
            && meta
                .and_then(|m| m.get("io.modelcontextprotocol/clientCapabilities"))
                .is_none()
        {
            return Some(error(
                id,
                -32602,
                "missing _meta io.modelcontextprotocol/clientCapabilities",
                None,
            ));
        }
    }

    Some(match method {
        "server/discover" => ok(
            id,
            json!({
                "supportedVersions": MODERN.iter().chain(LEGACY).collect::<Vec<_>>(),
                "capabilities": {"tools": {}, "prompts": {}},
                "instructions": INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "public",
            }),
        ),
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let version = if LEGACY.contains(&asked) {
                asked
            } else {
                LEGACY[0]
            };
            ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}, "prompts": {}},
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => ok(id, json!({})),
        "tools/list" => ok(
            id,
            json!({"tools": tools(), "ttlMs": 3_600_000, "cacheScope": "public"}),
        ),
        "prompts/list" => ok(
            id,
            json!({"prompts": prompts(), "ttlMs": 3_600_000, "cacheScope": "public"}),
        ),
        "prompts/get" => match get_prompt(&params) {
            Ok(r) => ok(id, r),
            Err(e) => error(id, -32602, &e, None),
        },
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call(name, &args) {
                Some(result) => ok(id, result),
                None => error(id, -32602, &format!("unknown tool: {name}"), None),
            }
        }
        _ => error(id, -32601, &format!("method not found: {method}"), None),
    })
}

fn tools() -> Value {
    let dpi = json!({"type": "integer", "enum": [203, 300, 600], "default": 203,
        "description": "Printer resolution in dots per inch."});
    let zpl = json!({"type": "string", "description": "ZPL II label code (^XA ... ^XZ)."});
    let template = json!({"type": ["object", "string"],
        "description": "AnooMark JSON template (object, or a JSON string), as import_zpl returns it."});
    let data = json!({"type": "object", "additionalProperties": {"type": ["string", "number", "boolean"]},
        "description": "Field values for the template's {{placeholders}}."});
    let ro = json!({"readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false});
    json!([
        {
            "name": "check_label",
            "title": "Preflight check a label",
            "description": "Check a label before it prints. Reads back every barcode from the printed dots with an independent decoder and compares it with the data the label asks for, checks quiet zones, label edges, bar widths and GS1 data. Give `zpl`, or `template` with `data`. Returns a report: `findings` with severity (error/warning), a stable `code` and a plain-language message, plus each barcode's expected and read data. A label with any error must not be printed.",
            "inputSchema": {"type": "object", "properties": {"zpl": zpl, "template": template, "data": data, "dpi": dpi}},
            "annotations": ro,
        },
        {
            "name": "compile_template",
            "title": "Compile a template to ZPL",
            "description": "Fill an AnooMark template with data and compile it to ZPL for the given resolution. Field data is escaped so it cannot inject printer commands. Fails with the reason when a required field is missing or invalid.",
            "inputSchema": {"type": "object", "properties": {"template": template, "data": data, "dpi": dpi}, "required": ["template"]},
            "annotations": ro,
        },
        {
            "name": "gs1",
            "title": "Check and convert GS1 data",
            "description": "Validate GS1 data (application identifiers, check digits, formats, pairing rules) given as a bracketed element string like (01)09520123456788(21)12345, unbracketed barcode data with GS separators, or a GS1 Digital Link URI; returns the elements, the element string, barcode data and a Digital Link URI.",
            "inputSchema": {"type": "object", "properties": {
                "input": {"type": "string"},
                "base": {"type": "string", "default": "https://id.gs1.org", "description": "Domain for the Digital Link URI."}
            }, "required": ["input"]},
            "annotations": ro,
        },
        {
            "name": "import_zpl",
            "title": "Import an existing label",
            "description": "Turn ZPL that existing label software or an ERP prints (BarTender, NiceLabel, Loftware, Dynamics 365 or hand-written) into an AnooMark JSON template. ^FN fields and D365 $Field$ markers become {{placeholders}}; anything not imported is listed in `warnings`. Replace the literal values that change per label (serials, lots, addresses) with placeholders before using the template for production.",
            "inputSchema": {"type": "object", "properties": {
                "zpl": zpl, "dpi": dpi,
                "name": {"type": "string", "description": "Template name.", "default": "imported"}
            }, "required": ["zpl"]},
            "annotations": ro,
        },
        {
            "name": "preview_label",
            "title": "Preview a label",
            "description": "Render ZPL as the printer would and return a PNG image of the label (one pixel per printer dot, at most about 4 megapixels), so you can look at it and compare it with a photo of the real label. Also returns the label size, every barcode found and any commands the previewer cannot draw. Text uses a similar installed font, not the printer's own, so widths are close but not exact; check_label is the authority on whether barcodes scan.",
            "inputSchema": {"type": "object", "properties": {
                "zpl": zpl, "dpi": dpi,
                "include_png": {"type": "boolean", "default": true, "description": "Return the PNG image."},
                "include_svg": {"type": "boolean", "default": false, "description": "Also return the SVG source (1 unit = 1 printer dot)."}
            }, "required": ["zpl"]},
            "annotations": ro,
        },
    ])
}

/// A tool result. `Err` is reported to the model as a tool error.
type ToolResult = Result<(String, Value), String>;

fn call(name: &str, args: &Value) -> Option<Value> {
    let r = match name {
        "check_label" => check_label(args),
        "compile_template" => compile_template(args),
        "gs1" => gs1(args),
        "import_zpl" => import_zpl(args),
        "preview_label" => preview_label(args),
        _ => return None,
    };
    Some(match r {
        Ok((text, mut structured)) => {
            let mut content = vec![json!({"type": "text", "text": text})];
            // An image travels as content, not in the structured result.
            if let Some(png) = structured.as_object_mut().and_then(|o| o.remove("png")) {
                content.push(json!({"type": "image", "data": png, "mimeType": "image/png"}));
            }
            json!({"content": content, "structuredContent": structured, "isError": false})
        }
        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
    })
}

fn dpi(args: &Value) -> Result<u32, String> {
    match args.get("dpi") {
        None | Some(Value::Null) => Ok(203),
        Some(v) => match v.as_u64() {
            Some(d @ (203 | 300 | 600)) => Ok(d as u32),
            _ => Err(format!("dpi must be 203, 300 or 600, not {v}")),
        },
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() > MAX_INPUT => {
            Err(format!("{key} is larger than {} MiB", MAX_INPUT >> 20))
        }
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    text_arg(args, key)?.ok_or_else(|| format!("missing {key}"))
}

fn template(args: &Value) -> Result<Option<Template>, String> {
    let json = match args.get("template") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => s.clone(),
        Some(v @ Value::Object(_)) => v.to_string(),
        Some(_) => return Err("template must be a JSON object or string".into()),
    };
    if json.len() > MAX_INPUT {
        return Err(format!("template is larger than {} MiB", MAX_INPUT >> 20));
    }
    Template::from_json(&json)
        .map(Some)
        .map_err(|e| format!("invalid template: {e}"))
}

fn data(args: &Value) -> Result<Data, String> {
    let mut out = Data::new();
    match args.get("data") {
        None | Some(Value::Null) => {}
        Some(Value::Object(m)) => {
            for (k, v) in m {
                let s = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => return Err(format!("data.{k} must be a string, number or boolean")),
                };
                out.insert(k.clone(), s);
            }
        }
        Some(_) => return Err("data must be an object of field values".into()),
    }
    Ok(out)
}

fn label_zpl(args: &Value, dpi: u32) -> Result<String, String> {
    match (text_arg(args, "zpl")?, template(args)?) {
        (Some(_), Some(_)) => Err("give either zpl or template, not both".into()),
        (Some(z), None) => Ok(z.to_string()),
        (None, Some(t)) => t
            .compile_zpl(&data(args)?, dpi)
            .map_err(|e| format!("template does not compile: {e}")),
        (None, None) => Err("give zpl, or template with data".into()),
    }
}

fn check_label(args: &Value) -> ToolResult {
    let dpi = dpi(args)?;
    let zpl = label_zpl(args, dpi)?;
    let report = anoomark_check::check_zpl(&zpl, dpi);
    let mut v = serde_json::to_value(&report).map_err(|e| e.to_string())?;
    v["passed"] = json!(report.passed());
    Ok((report.to_text(), v))
}

fn compile_template(args: &Value) -> ToolResult {
    let dpi = dpi(args)?;
    let t = template(args)?.ok_or("missing template")?;
    let zpl = t
        .compile_zpl(&data(args)?, dpi)
        .map_err(|e| format!("template does not compile: {e}"))?;
    Ok((zpl.clone(), json!({"zpl": zpl, "dpi": dpi})))
}

fn gs1(args: &Value) -> ToolResult {
    let input = required(args, "input")?;
    let base = text_arg(args, "base")?.unwrap_or("https://id.gs1.org");
    let m = anoomark_gs1::Message::parse(input).map_err(|e| format!("invalid GS1 data: {e}"))?;
    let elements: Vec<Value> = m
        .elements()
        .iter()
        .map(|e| {
            json!({"ai": e.ai, "value": e.value,
                "title": anoomark_gs1::lookup(&e.ai).map(|i| i.title.clone())})
        })
        .collect();
    let link = m.to_digital_link(base);
    let unchecked: Vec<Value> = m
        .unchecked()
        .into_iter()
        .map(|(ai, check)| json!({"ai": ai, "check": check}))
        .collect();
    let v = json!({
        "valid": true,
        "elements": elements,
        "element_string": m.to_bracketed(),
        "barcode_data": m.to_barcode_data().replace(anoomark_gs1::GS, "<GS>"),
        "digital_link": link.as_ref().ok(),
        "digital_link_error": link.as_ref().err().map(ToString::to_string),
        "not_checked": unchecked,
    });
    let text = format!(
        "valid GS1 data: {}{}",
        m.to_bracketed(),
        link.map(|l| format!("\ndigital link: {l}"))
            .unwrap_or_default()
    );
    Ok((text, v))
}

fn import_zpl(args: &Value) -> ToolResult {
    let zpl = required(args, "zpl")?;
    let dpi = dpi(args)?;
    let name = text_arg(args, "name")?.unwrap_or("imported");
    let imp = anoomark_core::import_zpl(zpl, dpi, name);
    let template = serde_json::to_value(&imp.template).map_err(|e| e.to_string())?;
    let text = format!(
        "imported {} elements and {} fields; {} warning(s){}\n{}",
        imp.template.elements.len(),
        imp.template.fields.len(),
        imp.warnings.len(),
        imp.warnings
            .iter()
            .map(|w| format!("\n- {w}"))
            .collect::<String>(),
        serde_json::to_string_pretty(&template).map_err(|e| e.to_string())?
    );
    Ok((
        text,
        json!({"template": template, "warnings": imp.warnings}),
    ))
}

fn preview_label(args: &Value) -> ToolResult {
    let zpl = required(args, "zpl")?;
    let dpi = dpi(args)?;
    let flag = |k: &str, d: bool| args.get(k).and_then(Value::as_bool).unwrap_or(d);
    let (include_png, include_svg) = (flag("include_png", true), flag("include_svg", false));
    let label = anoomark_zpl::render(zpl, dpi);
    let mm = |d: f64| (d * 25.4 / f64::from(dpi) * 10.0).round() / 10.0;
    let warnings: Vec<Value> = label
        .warnings
        .iter()
        .map(|w| json!({"command": w.command, "offset": w.offset, "message": w.message}))
        .collect();
    let symbols: Vec<Value> = label
        .symbols
        .iter()
        .map(|s| {
            json!({"symbology": s.symbology.name(), "area": [s.x, s.y, s.w, s.h],
                "rotation": s.rotation, "data": s.data, "gs1": s.gs1})
        })
        .collect();
    let mut v = Map::new();
    v.insert("dpi".into(), json!(dpi));
    v.insert("size_mm".into(), json!([mm(label.width), mm(label.height)]));
    v.insert("size_dots".into(), json!([label.width, label.height]));
    v.insert("symbols".into(), json!(symbols));
    v.insert("warnings".into(), json!(warnings));
    let mut text = format!(
        "{} x {} mm label at {dpi} dpi, {} barcode(s), {} warning(s)",
        mm(label.width),
        mm(label.height),
        label.symbols.len(),
        label.warnings.len()
    );
    let svg = label.to_svg();
    if include_png {
        let png = crate::png::svg_to_png(&svg, (label.width, label.height), 1.0)?;
        v.insert("png".into(), json!(STANDARD.encode(png)));
        if !crate::png::have_fonts() {
            text.push_str("\nNo fonts are installed here, so the image has no text.");
        }
    }
    if include_svg {
        text.push('\n');
        text.push_str(&svg);
        v.insert("svg".into(), json!(svg));
    }
    Ok((text, Value::Object(v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpc(method: &str, params: Value) -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        serde_json::from_str(&handle(&line.to_string()).expect("a reply")).unwrap()
    }

    fn modern() -> Value {
        json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}})
    }

    fn tool(name: &str, args: Value) -> Value {
        let r = rpc(
            "tools/call",
            json!({"name": name, "arguments": args, "_meta": modern()}),
        );
        r["result"].clone()
    }

    #[test]
    fn legacy_initialize_negotiates() {
        let r = rpc(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "t", "version": "1"}}),
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "anoomark");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = rpc("initialize", json!({"protocolVersion": "2099-01-01"}));
        assert_eq!(r["result"]["protocolVersion"], LEGACY[0]);
        assert!(handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert_eq!(rpc("ping", json!({}))["result"]["resultType"], "complete");
    }

    #[test]
    fn modern_discover_and_version_errors() {
        let r = rpc("server/discover", json!({"_meta": modern()}));
        assert_eq!(r["result"]["supportedVersions"][0], "2026-07-28");
        assert_eq!(r["result"]["resultType"], "complete");
        assert_eq!(r["result"]["cacheScope"], "public");
        assert_eq!(
            r["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
            "anoomark"
        );
        let r = rpc(
            "tools/list",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01",
                "io.modelcontextprotocol/clientCapabilities": {}}}),
        );
        assert_eq!(r["error"]["code"], -32022);
        assert_eq!(r["error"]["data"]["requested"], "1900-01-01");
        let r = rpc(
            "tools/list",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
        );
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn tools_are_listed_in_order() {
        let r = rpc("tools/list", json!({"_meta": modern()}));
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "check_label",
                "compile_template",
                "gs1",
                "import_zpl",
                "preview_label"
            ]
        );
        assert!(r["result"]["ttlMs"].is_number());
    }

    #[test]
    fn protocol_errors() {
        let v: Value = serde_json::from_str(&handle("not json").unwrap()).unwrap();
        assert_eq!(v["error"]["code"], -32700);
        let v: Value = serde_json::from_str(&handle("[1,2]").unwrap()).unwrap();
        assert_eq!(v["error"]["code"], -32600);
        assert_eq!(rpc("nope", json!({}))["error"]["code"], -32601);
        assert_eq!(
            rpc("tools/call", json!({"name": "nope"}))["error"]["code"],
            -32602
        );
    }

    const GOOD: &str = "^XA^PW609^LL406^FO80,60^BY3^BCN,120,Y,N,N^FDAB-12345^FS^XZ";

    #[test]
    fn check_label_reports_pass_and_fail() {
        let r = tool("check_label", json!({"zpl": GOOD}));
        assert_eq!(r["isError"], false);
        assert_eq!(r["structuredContent"]["passed"], true);
        assert_eq!(r["structuredContent"]["symbols"][0]["read"], "AB-12345");
        let r = tool(
            "check_label",
            json!({"zpl": "^XA^PW406^LL203^FO250,40^BY3^BCN,80,Y,N,N^FDAB-12345^FS^XZ"}),
        );
        assert_eq!(r["structuredContent"]["passed"], false);
        assert_eq!(r["structuredContent"]["findings"][0]["code"], "off_label");
        assert!(r["content"][0]["text"].as_str().unwrap().contains("FAIL"));
    }

    #[test]
    fn import_compile_check_round_trip() {
        let imp = tool("import_zpl", json!({"zpl": GOOD, "name": "demo"}));
        assert_eq!(imp["isError"], false, "{imp}");
        let template = imp["structuredContent"]["template"].clone();
        assert_eq!(template["name"], "demo");
        let zpl = tool(
            "compile_template",
            json!({"template": template, "dpi": 300}),
        );
        assert_eq!(zpl["isError"], false, "{zpl}");
        let z = zpl["structuredContent"]["zpl"].as_str().unwrap();
        assert!(z.starts_with("^XA"));
        let chk = tool("check_label", json!({"template": template, "dpi": 300}));
        assert_eq!(chk["structuredContent"]["passed"], true, "{chk}");
    }

    #[test]
    fn template_errors_are_tool_errors() {
        let r = tool("compile_template", json!({"template": {"nope": 1}}));
        assert_eq!(r["isError"], true);
        let r = tool("check_label", json!({}));
        assert_eq!(r["isError"], true);
        let r = tool("check_label", json!({"zpl": GOOD, "dpi": 150}));
        assert_eq!(r["isError"], true);
    }

    #[test]
    fn gs1_and_preview() {
        let r = tool("gs1", json!({"input": "(01)09520123456788(10)ABC1"}));
        assert_eq!(
            r["structuredContent"]["element_string"],
            "(01)09520123456788(10)ABC1"
        );
        assert!(r["structuredContent"]["digital_link"]
            .as_str()
            .unwrap()
            .starts_with("https://id.gs1.org/01/09520123456788"));
        let r = tool("gs1", json!({"input": "(01)09520123456789"}));
        assert_eq!(r["isError"], true);
        assert!(r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("should be 8"));
        let r = tool("preview_label", json!({"zpl": GOOD, "include_png": false}));
        assert_eq!(r["structuredContent"]["size_mm"], json!([76.2, 50.8]));
        assert_eq!(
            r["structuredContent"]["symbols"][0]["symbology"],
            "Code 128"
        );
        assert!(r["structuredContent"].get("svg").is_none());
        assert_eq!(r["content"].as_array().unwrap().len(), 1);
        let r = tool("preview_label", json!({"zpl": GOOD}));
        assert_eq!(r["content"][1]["type"], "image");
        assert_eq!(r["content"][1]["mimeType"], "image/png");
        let png = STANDARD
            .decode(r["content"][1]["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(r["structuredContent"].get("png").is_none());
        assert!(r["structuredContent"].get("svg").is_none());
        let r = rpc("prompts/list", json!({"_meta": modern()}));
        assert_eq!(r["result"]["prompts"][0]["name"], "label_engineer");
        let r = rpc(
            "prompts/get",
            json!({"name": "label_engineer", "arguments": {"source": "pallet.jpg"}, "_meta": modern()}),
        );
        let text = r["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(text.starts_with("# AI label engineer playbook") && text.ends_with("pallet.jpg\n"));
        let r = rpc("prompts/get", json!({"name": "nope", "_meta": modern()}));
        assert_eq!(r["error"]["code"], -32602);
        let r = tool("preview_label", json!({"zpl": GOOD, "include_svg": true}));
        assert!(r["structuredContent"]["svg"]
            .as_str()
            .unwrap()
            .starts_with("<svg"));
    }
}
