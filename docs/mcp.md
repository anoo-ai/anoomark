# AI tools (MCP server)

`anoomark mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server on stdio, so an AI assistant or agent can work with labels the same way a person does with the CLI: import a label another system prints, fill and compile templates, preview them, and run the [preflight check](check.md) until it passes.

The server is read-only. Its tools are pure functions of their arguments: they never print, store, read files or reach the network. Printing stays with the edge agent, behind a person's approval.

## Tools

| Tool | What it does |
|---|---|
| `check_label` | Preflight check of ZPL, or of a template with data: every barcode read back and compared with its data, quiet zones, label edges, bar widths, GS1 data. Returns the report with `passed`, findings (severity, code, message) and each barcode's expected and read data. |
| `compile_template` | Fill an AnooMark template with data and compile it to ZPL at 203, 300 or 600 dpi. |
| `gs1` | Validate GS1 data and convert between an element string, barcode data and a GS1 Digital Link URI. |
| `import_zpl` | Turn ZPL from BarTender, NiceLabel, Loftware, Dynamics 365 or hand-written code into an AnooMark template, with warnings for anything not imported. |
| `preview_label` | Render ZPL to a true-to-scale SVG, with the label size, barcodes found and anything the previewer cannot draw. |

Each tool returns a short text summary for the model and the full result as structured JSON.

A typical loop: `import_zpl` an existing label, replace the values that change with `{{placeholders}}`, `compile_template` with sample data, `check_label`, fix what it reports, and check again until there are no errors. A person then reviews and approves the template on the agent's review page before anything prints.

## Set up

Install AnooMark (see the [README](../README.md#install)) so `anoomark` is on your `PATH`, then add the server to your assistant.

Claude Code:

```bash
claude mcp add anoomark -- anoomark mcp
```

Claude Desktop, Cursor, VS Code and other clients that read an `mcpServers` config:

```json
{
  "mcpServers": {
    "anoomark": { "command": "anoomark", "args": ["mcp"] }
  }
}
```

On Windows, use the full path to `anoomark.exe` if it is not on `PATH`.

## Protocol

The server supports the stateless 2026-07-28 revision (per-request `_meta`, `server/discover`) and the earlier revisions that open with `initialize` (2024-11-05 to 2025-11-25), so current and older clients both work. Messages are newline-delimited JSON-RPC on stdin and stdout; the server logs to stderr. Inputs are limited to 4 MiB each.
