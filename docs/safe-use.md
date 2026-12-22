# Using AnooMark safely

This page is practical advice. It adds no terms: the [LICENSE](../LICENSE)
governs, and you do not have to accept it to download or run AnooMark, only
to change or pass it on.

## What you can and cannot count on

AnooMark is pre-alpha. It is provided without warranty, and its authors are
not liable for damage from using it, to the extent the law allows (LICENSE
sections 15 to 17). That covers lost data, wrong labels and stopped lines. If
you need a warranty, a liability commitment or guaranteed response times,
those come only with a signed [commercial agreement](../COMMERCIAL.md).

**Demos and most tests use an emulated printer.** The Dynamics 365 tests ran
in a real D365 trial, but the last step, the printer, was emulated. Results
on physical printers are listed in [printer-testing.md](printer-testing.md).

## Before production

1. **Test on every printer model and label stock you use**, with the
   [printer test](printer-testing.md). Scan the barcodes with the scanners
   your people and customers use.
2. **Run it beside your current system** for a few weeks. Compare labels, and
   agree who decides to switch and how you would switch back.
3. **Keep a way to print without AnooMark**, and try it once.
4. **Set up [backups](backup-restore.md)** that leave the machine, and
   practise one restore.
5. **Turn on [alerts](alerts.md)** so a stopped printer is noticed.
6. **Use [approvals](template-approvals.md)** with two people. The automatic
   check reads barcodes; only a person can say the content is right.
7. **Upgrade one site first**, outside working hours, and print a test label.

## Where a wrong label can hurt someone

For medicines, medical devices, food allergens, chemicals and dangerous
goods, do not make AnooMark the only control. It is not a validated system
under rules such as FDA 21 CFR Part 11 or EU GMP Annex 11. Keep your
independent check of every label or batch, and your own validation.

## Duplicates

A label can print twice after a crash ([why](outages.md#limits)). Where a
serial number or SSCC must be unique, check the `job_resumed` records in the
audit log after an outage and destroy duplicates.
