# Security policy

AnooMark sends data to physical devices on factory and warehouse networks and is meant to sit close to ERP systems. We take security reports seriously.

## Reporting a vulnerability

**Please do not open a public issue.** Report privately by either:

- using GitHub's **[private vulnerability reporting](https://github.com/anoo-ai/anoomark/security/advisories/new)**, or
- emailing **geeta@anoo.ai** with "SECURITY" in the subject.

Include a description, affected version or commit, reproduction steps, and the impact you expect. A proof of concept helps.

## What to expect

| Step | Target |
|---|---|
| Acknowledge your report | 3 business days |
| Initial assessment and severity | 10 business days |
| Fix or mitigation for high/critical issues | 90 days, usually sooner |

We will keep you updated, credit you in the advisory unless you prefer otherwise, and coordinate a disclosure date with you.

## Supported versions

AnooMark is pre-1.0. Security fixes land on `main` and in the next release only.

## Scope

In scope: everything in this repository, including template parsing, ZPL parsing and rendering, the CLI, and (once released) the edge agent and connectors. Examples of issues we want to hear about: crashes or resource exhaustion from untrusted templates or ZPL, injection of printer commands through field data, authentication or authorization flaws in network-facing components, and unsafe handling of credentials.

Out of scope: vulnerabilities in printers or their firmware (report those to the vendor), and issues that require an already-compromised host.

## Telling users

A fixed vulnerability is published as a GitHub security advisory with the affected versions. A release that can damage data or print wrong labels is withdrawn as described in [docs/releasing.md](docs/releasing.md#withdrawing-a-bad-release).

## Safe harbor

We will not pursue legal action against good-faith research that follows this policy, avoids privacy violations and service disruption, and gives us reasonable time to respond before disclosure.
