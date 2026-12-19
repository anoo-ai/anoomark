# Governance

This document says who makes decisions in AnooMark, how they are made, and how that will change as the project grows. It is short on purpose: AnooMark is young, and the rules should match the project as it really is today, then grow with it.

## Today: a company-led project

AnooMark is started and maintained by **ANOO Intelligence, LLC**. The company holds the copyright in its own code, the AnooMark trademark, and the right to offer AnooMark under a commercial license (see [COMMERCIAL.md](COMMERCIAL.md)). Today there is one maintainer team, inside ANOO Intelligence, listed in [MAINTAINERS.md](MAINTAINERS.md).

That is a common starting point for open-source infrastructure, and it comes with commitments that hold whatever the company decides later:

1. **What is open stays open.** Every release published under an open-source license stays available under that license. The [CLA](CLA.md) contains the same commitment for every contribution: it will always be available under an OSI-approved license.
2. **Permissive libraries stay permissive.** The standards libraries (`anoomark-zpl`, `anoomark-gs1`, `anoomark-uii`, and those that follow) are licensed `MIT OR Apache-2.0`. We will not relicense them to anything more restrictive.
3. **Security fixes reach the open edition.** A security fix for code that is in the open-source edition is released there first or at the same time as in any commercial edition, never only in a commercial one.
4. **Decisions in public.** Design decisions that affect users are recorded as architecture decision records in [docs/decisions/](docs/decisions/), and roadmap discussion happens in public issues.

## Roles

| Role | Who | What they can do |
|---|---|---|
| **User** | Anyone using AnooMark | Open issues, report printer compatibility, join discussions |
| **Contributor** | Anyone whose issue, doc, test or code is accepted | Everything a user can, plus credit in release notes |
| **Committer** | Contributors invited by the maintainers after sustained, high-quality work | Review and approve pull requests in the areas they know; triage issues |
| **Maintainer** | Listed in [MAINTAINERS.md](MAINTAINERS.md) | Merge, release, set direction, enforce the Code of Conduct, handle security reports |

Outside code contributions open once the CLA has been reviewed; until then, see [CONTRIBUTING.md](CONTRIBUTING.md).

## How decisions are made

- **Day-to-day changes** (bug fixes, docs, tests, small features) are decided in the pull request. One maintainer approval and green CI are enough.
- **Significant changes** (a new connector or printer language, a change to the template format, the agent API or a library's public API, a new dependency with a large footprint) start as an issue labelled `proposal` and stay open for comment for at least 7 days. The outcome is recorded as a decision record in `docs/decisions/`.
- **Disagreements** are settled by discussion first. If that does not converge, the maintainers decide, and say why in writing on the issue.
- **Licensing, trademark and security-disclosure policy** are decided by ANOO Intelligence, LLC, and any change is announced in the changelog and in a public issue before it takes effect.

## Becoming a committer or maintainer

Committers are invited by the maintainers after a track record of accepted contributions, helpful reviews or printer and ERP testing, typically over at least three months. Maintainers are chosen from committers. People from other organizations are welcome in both roles; how much someone contributes counts, not who employs them.

A committer or maintainer who is inactive for six months may be moved to emeritus status, and can return by asking.

## Security

Security reports go to the process in [SECURITY.md](SECURITY.md), never to public issues. Maintainers handle them privately and publish an advisory when a fix is available.

## Code of Conduct

Everyone in the project follows the [Code of Conduct](CODE_OF_CONDUCT.md). Maintainers enforce it; reports go to the contact listed there.

## Where this is heading

As AnooMark gains outside committers and users who depend on it, we intend to move the standards libraries toward neutral, multi-organization governance: a steering group that includes maintainers from outside ANOO Intelligence, and, if the community wants it, a home in an open-source foundation. Any such change will be proposed in a public issue first.

## Changing this document

Changes to this file follow the "significant change" process above.
