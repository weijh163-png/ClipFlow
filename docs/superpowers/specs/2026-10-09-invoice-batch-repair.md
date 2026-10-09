# Invoice reconciliation: project batches and signed reversals

## Approved behavior

Keep the compact, residual-first interface. Match complete vouchers before partial
voucher rows; exact integer-cent amounts remain mandatory. Among equal-amount
solutions, prefer customer names, abbreviations and project remarks. Different
invoice buyers and posting dates do not prohibit matching.

## Correction

Reserve exact, project-supported invoice batches before broad amount-only
allocation can consume their component invoices. Project labels come from the
imported ledger; invoice remarks and unambiguous project references identify
candidate pools. Continuous source batches can contain up to 200 invoices.
These preferences do not disable later amount-only matching. Source row IDs and
the central occupancy validator prevent reuse in each reconciliation dimension.

Offset equal positive and negative ledger rows within a voucher, or across
vouchers when their account, customer and project agree. Keep source rows and
signed values unchanged. Reuse validated income voucher groups for VAT wherever
the corresponding VAT sum is exact. Unresolved rows remain visible even when
their aggregate difference is zero.

## Cloud review

Keep AI full review and AI settings on the main toolbar. Send all original
spreadsheet cells and normalized records, plus existing group identities and
statuses. Generated group explanations are available through read_groups, to
avoid duplicating lengthy boilerplate in the initial context. Include a decoded
remaining-record view. search_combinations performs bounded exact arithmetic;
the model selects evidence and submits record IDs. Reject invalid IDs, duplicate
occupancy, amount errors and incomplete ledger coverage.

Pin the default OpenRouter model instead of sorting models by context size.
The selected default is inclusionai/ling-3.1-flash, currently listed at zero
prices. Pinning is conditional on live catalog pricing, not its name or a
promise of permanent availability. Retain a zero-price provider
cap, account privacy settings and manual-only DeepSeek Flash fallback. Do not
promise a permanent free tier. Remove tool definitions at finalization when
providers reject tool_choice=none. Record actual model and usage per round.
Assemble streaming content/tool fragments into one complete response for both
reconciliation modules. Reject truncated streams and upstream error envelopes;
perform only bounded retries on the same model.

## Validation

Synthetic regressions cover project batches competing with unrelated equal
amounts, signed reversals across vouchers, exact amounts, duplicate prevention,
source preservation, all four match cardinalities and independent VAT coverage.
Private workbook and live cloud acceptance tests are explicitly opt-in, use
environment-supplied paths and never write the user's reconciliation database.
Private inputs, raw acceptance output, model responses and credentials are not
part of the Git submission.
