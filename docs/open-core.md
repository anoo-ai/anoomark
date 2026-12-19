# What is open and what is paid

AnooMark is open core. Everything a plant needs to design, check, approve
and print its own labels is open source and stays that way. ANOO earns its
money from the AI label engineer, which does the label work for a plant,
and from commercial licenses and support.

## Open source, in this repository

| Part | License |
|---|---|
| Label engine: templates, compiler, preview, import of ZPL (`anoomark-core`, `anoomark-cli`) | AGPL-3.0 |
| Edge agent: print queue, printer status, approvals, audit log, review page, alerts, fleet view, failover (`anoomark-agent`) | AGPL-3.0 |
| Dynamics 365 connector (`anoomark-d365`) | AGPL-3.0 |
| ZPL parser and renderer, preflight check, GS1 and UII libraries (`anoomark-zpl`, `anoomark-check`, `anoomark-gs1`, `anoomark-uii`) | MIT OR Apache-2.0 |
| AI tool interface (`anoomark mcp`) and the basic `label_engineer` prompt: one person, one label at a time, with their own AI assistant | AGPL-3.0 |

Free means complete. You can run a plant on it with no license key, no
label or printer limits, and no phone-home.

## Paid, from ANOO

**AnooMark Engineer**, the AI label engineer, is closed source and sold per
plant or per migration:

- **Bulk migration**: ANOO's AI moves a plant's whole label library (often
  hundreds of labels) from photos, PDFs or the old system's printer output
  into AnooMark templates, checked and ready for approval.
- **Shadow mode**: the plant's real print jobs are rendered by AnooMark
  next to the old system's output, and every difference is reported before
  switch-over.
- **Ongoing label work**: changes on request, re-checks across every
  printer after each change.
- **Rule packs**: retailer and regulator requirements (GS1, UDI, GHS,
  retailer compliance manuals) kept up to date.
- **Validation pack** for audited plants.
- Support, response times and a named contact.

**Commercial license**: the open parts under terms other than the AGPL,
for companies that embed AnooMark in a product they sell or whose policy
rules out the AGPL. See [COMMERCIAL.md](../COMMERCIAL.md).

## Our promises

- Nothing in this repository will move behind a paywall or become
  closed. New features may be paid, but what is open stays open.
- The open engine never depends on AnooMark Engineer or on any ANOO
  service. Plants print offline, on their own hardware.
- The paid product talks to the open engine only through public
  interfaces (the CLI, the agent API and the MCP tools), the same ones
  anyone can use.
- Your templates, data and labels are yours, whichever way you use
  AnooMark.
