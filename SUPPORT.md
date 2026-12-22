# Support

## Labels stopped printing, or print wrong

1. **Get printing again.** Use your other way of printing. If an upgrade
   caused it, go back: [which problem, which step](docs/backup-restore.md#which-problem-which-step).
2. **Set wrong labels aside** and stop goods that carry them.
3. **Keep the evidence** before you repair anything: run
   `anoomark-agent backup`, or copy the whole data folder if that fails, and
   save the log.
4. **Tell us.** Open a [bug report](https://github.com/anoo-ai/anoomark/issues/new?template=bug.yml)
   and start its title with `[site down]` or `[wrong label]`. Do not post
   label data, tokens or customer names; for anything confidential write to
   **geeta@anoo.ai** with "AnooMark: site down" in the subject.

We look at these reports first, and if the cause is a release we
[withdraw it](docs/releasing.md#withdrawing-a-bad-release).

## Everything else

| | |
|---|---|
| Bug, question about behaviour, idea | [GitHub issues](https://github.com/anoo-ai/anoomark/issues/new/choose) |
| How your printer behaves | [Printer compatibility report](https://github.com/anoo-ai/anoomark/issues/new?template=printer.yml) |
| Security hole | Privately, as in [SECURITY.md](SECURITY.md) |
| Support with agreed response times, warranty | [Commercial agreement](COMMERCIAL.md) |

## What to expect

Free support is best effort by a very small team, with no promised response
time. Fixes go into the next release; older versions are not patched while
AnooMark is before 1.0. If your plant needs someone to answer at 3 a.m., do
not depend on free support.
