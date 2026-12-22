# Releasing

## Requirements

[`release/requirements.json`](../release/requirements.json) lists what must
be true before a release. The release workflow checks it first and builds
nothing for a version while a requirement is open; CI checks that the
evidence for each met requirement still exists.

| Requirement | Needed for |
|---|---|
| Automatic backup before a new version opens a site's data | every release |
| Importing never silently replaces an existing label | every release |
| A damaged or wrongly changed template can be recovered | every release |
| Accepted print jobs outlive a crash and a printer outage | every release |
| Demos say that the printer is emulated | every release |
| Users know where to report harm, and we can withdraw a release | every release |
| The [printer test](printer-testing.md) passed on a physical printer | every release |
| A lawyer reviewed the license, commercial terms and liability wording | 1.0 and any production use we recommend or sell |

```sh
python3 scripts/release-requirements.py          # the list and its evidence
python3 scripts/release-requirements.py v0.3.0   # may this version go out?
```

Mark a requirement met in the same pull request that adds its evidence. The
requirements were set by the maintainer; removing or weakening one is their
decision, not a way to get a build through.

## Steps

1. Changelog, version, [release notes](../.github/release-notes.md).
2. Run the *Release* workflow on `main` with the version. It builds every
   target, tests the packages, writes `SHA256SUMS`, SBOMs and provenance
   attestations, and drafts the release.
3. Check the draft: install it from the archive, upgrade a copy of a site
   that runs the previous version, print a test label, and run
   `gh attestation verify` on one file.
4. Publish.

## Withdrawing a bad release

Withdraw a release that can lose data, print wrong labels, stop printing or
open a security hole. Do it first and investigate after.

1. Edit the release: put **WITHDRAWN** and one sentence of why at the top of
   its notes, and mark it as a pre-release, so that the install scripts stop
   choosing it. Leave the tag, so that sites can tell what they run.
2. Delete its program archives if running them is dangerous.
3. Open a pinned issue: affected versions, how to tell, what to do now (which
   version to install, which backup to restore). For a security hole, publish
   an advisory instead.
4. Fix, add a test that would have caught it, and release a new version.
   Never replace the files of a published one.
5. Write down in the issue what happened and what changed.
