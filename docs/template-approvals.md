# Template versions, approvals and users

A label that goes on a medical device, a drug pack or a pallet of food has
to be right, and an auditor will ask who changed it and who signed it off.
The agent keeps every version of every template, prints only an approved
version, and requires a second person to approve each change (the
"four-eyes" rule). Every step lands in the [audit log](audit.md).

## Users and roles

Give each person or system its own token. The config holds only the
token's SHA-256, so it contains no secrets:

```sh
anoomark-agent new-token --user priya
```

prints a token to hand to Priya and the entry to paste into `agent.toml`:

```toml
[[users]]
name = "priya"
roles = ["edit"]
token_sha256 = "6f1c…"

[[users]]
name = "sam"
roles = ["approve", "audit"]
token_sha256 = "…"

[[users]]
name = "d365"           # the ERP's label service printer token
roles = ["print"]
token_sha256 = "…"
```

| Role | May |
|---|---|
| `print` | submit print jobs (API and the D365 connector) |
| `edit` | create template drafts |
| `approve` | approve or reject drafts written by someone else |
| `audit` | read and verify the audit log |
| `admin` | everything |

Every user may read printers, jobs and templates. `GET /v1/me` shows who a
token belongs to.

The old single shared secret (`auth_secret_env` or `auth_secret_file`)
still works and acts as user `api` with every role. With only that secret,
everyone is the same user, so nobody can approve anyone else's draft: add
`[[users]]` to use approvals.

## The life of a template

```
draft ──approve (someone else)──▶ approved ──(newer version approved)──▶ superseded
  └────reject (approver, or the author withdrawing it)──▶ rejected
```

1. An editor submits the template JSON (the [template format](templates.md)).
   It is checked like any template and stored as the next version, as a
   draft:

   ```sh
   curl -X POST -H "Authorization: Bearer $PRIYA" --data-binary @bin.json \
     "http://127.0.0.1:8080/v1/templates/bin/versions?note=bigger%20location%20text"
   ```

2. An approver who is not the author looks at it on the review page (below)
   or with `GET /v1/templates/bin/versions/2`, and approves it, or rejects it
   with a note:

   ```sh
   curl -X POST -H "Authorization: Bearer $SAM" -d '{"note":"checked against spec rev C"}' \
     http://127.0.0.1:8080/v1/templates/bin/versions/2/approve
   ```

3. From that moment print jobs for `bin` use version 2. Version 1 becomes
   `superseded`, and stays on disk with who approved it and when.

Jobs always print the current approved version; a template with drafts but
no approved version refuses jobs with 409. To roll back, submit the old JSON
again as a new version and approve it; an old draft cannot be approved over
a newer approved version.

Template names are 1 to 64 lower-case letters, digits, `-`, `_` or `.`.

## Reviewing in the browser

Open `http://<agent>/preview` (for example `http://127.0.0.1:8080/preview` on
the agent's PC) and paste your token. Pick a template: the draft and the
approved version are drawn side by side with the same sample data, which
you can change, at 203, 300 or 600 dpi. Approvers see Approve and Reject
buttons under a draft; authors can withdraw their own.

The page keeps the token only for the browser tab (session storage) and
loads no outside scripts or fonts. Under each preview is the [label check](#the-label-check). It is a preview, not an editor: edit the
JSON (or import existing ZPL with `anoomark import`) and submit it as a new
version.

The same rendering is available as `POST /v1/preview` with
`{"template": "bin", "version": 2, "data": {...}, "dpi": 203}` (omit
`version` for the version that prints today); it returns the SVG, the ZPL
and any warnings.

## The label check

Before an approval goes through, the agent renders the draft and runs the
[preflight check](check.md): every barcode is read back from the printed
dots with an independent decoder, and quiet zones, the label edges, bar
widths and GS1 data are checked. The review page shows the same report
under each version, so the approver sees it before deciding.

The check uses the sample data from the page (the approve request sends
it as `data` and `dpi`); without data, each field's default, or a
placeholder such as `SAMPLE`.

- **No errors**: the approval goes through. Warnings are shown but do not
  block.
- **Errors** (a barcode that does not scan, scans as the wrong data, runs
  off the label, or carries invalid GS1 data): the approval is refused
  with 409 and the report. To approve anyway, for example because the
  line uses wider stock than the template says, tick "Approve anyway" and
  write why in the note (`"override_check": true` with a `note` in the
  API).
- **Sample data that does not fit the template** (a required field with
  no default, a value that is too long): the check is skipped, and the
  approval goes through.

```sh
curl -X POST -H "Authorization: Bearer $SAM" \
  -d '{"data":{"loc":"A-01"},"dpi":203}' \
  http://127.0.0.1:8080/v1/templates/bin/versions/2/approve
```

The audit record of every approval says what the check found, for
example `check passed at 203 dpi` or
`wide stock on line 2 [check found 1 error(s) at 203 dpi (off_label)]`.

The check covers how the label is drawn, not whether its content is right
for the product: that is still the approver's job.

## Fixed templates from `templates_dir`

Templates in `templates_dir` keep working as before: they print without
approval, because whoever can write that folder already controls the
agent's host. To bring one under approvals, submit the same JSON as a draft
with the same name and approve it; once a version is approved it replaces
the file template, and you can delete the file.

## On disk

`template_store` (default `template-store/`) holds one folder per template,
with `<version>.json` (the exact JSON submitted) and `<version>.meta.json`
(state, author, reviewer, times, notes, SHA-256 of the JSON). The agent
refuses to start if a version's JSON no longer matches its SHA-256. Do not
edit these files. The agent backs them up before a new version runs, and
`anoomark-agent backup` does it any time; to recover a damaged folder see
[backup and restore](backup-restore.md).

## API

| Method | Path | Role |
|---|---|---|
| GET | `/v1/templates` | any |
| GET | `/v1/templates/{name}` | any |
| GET | `/v1/templates/{name}/versions/{v}` | any |
| POST | `/v1/preview` | any |
| POST | `/v1/templates/{name}/versions` (body: template JSON, `?note=`) | `edit` |
| POST | `/v1/templates/{name}/versions/{v}/approve` (`{"note": ...}`) | `approve`, not the author |
| POST | `/v1/templates/{name}/versions/{v}/reject` (`{"note": ...}`) | `approve`, or the author |

## What this is and is not

This gives a controlled, attributable change process with the evidence an
auditor asks for. It is not, on its own, a validated system under FDA 21
CFR Part 11 or EU GMP Annex 11: those also need your own procedures,
validation, identity management (named accounts, not shared tokens) and
usually electronic signatures with a stated meaning. Signed approvals and
single sign-on are on the roadmap.
