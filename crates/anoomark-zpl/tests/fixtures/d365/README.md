# Dynamics 365 capture

`mobile-receiving-license-plate.zpl` is the ZPL that a Dynamics 365 Supply Chain Management trial sent to AnooMark's external label service on 18 December 2026, during the live mobile receiving test in [docs/poc/results.md](../../../../../docs/poc/results.md): purchase order receiving in the Warehouse Management app, item `A0001`, quantity 10, license plate `000USMF-0000000055`. It is two jobs as the agent received them, byte for byte: D365's printer setup format, then the label.

The layout is Microsoft's "License plate" demo layout and the values are the trial's demo data (legal entity USMF); nothing in it is a real customer's. It was captured from our own print spool, not taken from any vendor file or software.

`tests/d365_capture.rs` checks that the preview keeps the captions ("Item:", "Qty:") clear of their values, that no text fields overlap, and that the barcode reads back.
