# 0001: Use a Contributor License Agreement, not a DCO

- Status: accepted
- Date: 2026-12-09

## Context

AnooMark is dual-licensed: AGPL-3.0 for everyone, plus a commercial license sold by ANOO Intelligence, LLC to organizations that cannot accept AGPL terms. Revenue from the commercial license funds full-time development.

To offer outside contributions under the commercial license, the licensor needs the right to relicense them. There are two common contribution mechanisms:

- **Developer Certificate of Origin (DCO)**: contributors add `Signed-off-by` to commits, certifying that they have the right to submit the work *under the project's open-source license*. It grants no additional rights.
- **Contributor License Agreement (CLA)**: contributors grant the maintainer an explicit license, which can include the right to sublicense on other terms.

## Decision

Use a CLA. Contributors **keep their copyright** and grant ANOO Intelligence, LLC a broad license, including the right to sublicense under commercial terms, plus a patent license. In return, the CLA commits ANOO to keep every accepted contribution available under the AGPL or another OSI-approved license. The CLA also includes a clean-room representation that matches our [clean-room policy](../clean-room.md).

Signing is automated with the CLA Assistant Lite GitHub Action. Contributors sign once, by commenting on their first pull request, and signatures are stored in this repository.

## Consequences

- A DCO alone would make the dual-license model legally impossible for outside contributions, so it was not enough by itself.
- A CLA adds friction and some developers distrust them. We reduce that with a license grant instead of copyright assignment, the open-source commitment in section 4, one-comment signing, and plain-language documentation.
- Corporate contributors may need a corporate CLA; we provide one on request.
- The CLA text should be reviewed by counsel before the repository is made public.
