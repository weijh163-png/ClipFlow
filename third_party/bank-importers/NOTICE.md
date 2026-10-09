# Bank format provenance

This product includes bank field-convention adaptations and regression fixtures from:

- Project: **double-entry-generator** (deb-sig and contributors)
- Repository: https://github.com/deb-sig/double-entry-generator
- Revision: `97a4f653347dcacfc383580ab00d78d7e8eeda8f`
- License: Apache License 2.0, reproduced in `LICENSE` beside this file.

Field conventions were reviewed in `pkg/provider/{bocom_debit,abc_debit,ccb,icbc,cmb}/parse.go` and the corresponding examples. The native Rust implementation in `src-tauri/src/bank_formats.rs` adapts those conventions to the application's record schema; it does not embed or invoke the upstream Go executable. The application retains its own amount/direction checks and never derives direction from summaries, nets simultaneous income/expense, or selects only one populated side.

The following upstream sample files are included unchanged under `fixtures/` for regression tests (not user's financial records):

| Local file | Upstream file |
|---|---|
| abc.csv | example/abc_debit/example-abc_debit-records.csv |
| bocom.csv | example/bocom_debit/example-bocom_debit-records.csv |
| cmb.csv | example/cmb/debit/example-cmb-records.csv |
| icbc-v1.csv | example/icbc/debit-v1/example-icbc-debit-v1-records.csv |
| icbc-v2.csv | example/icbc/debit-v2/example-icbc-debit-v2-records.csv |
| ccb.xls | example/ccb/交易明细_xxxx_2025xxxx_2025xxxx.xls |

The original examples' copyright and license remain with their respective contributors. No endorsement is implied. Adaptations and application-specific validation were added on 2026-10-07. The upstream root at this revision has no separate NOTICE file.

## china_bean_importers field adaptations (2026-10-07)

- Repository: https://github.com/jiegec/china_bean_importers
- Revision: `0c69ec90f2b48f044481d14492ed90e5449ac315`
- Copyright: Jiajie Chen and Shengqi Chen; MIT license reproduced in `LICENSE-china-bean-importers-MIT`.
- Reviewed modules: `ccb_debit_card`, `cmbc_debit_card`, `cmbc_credit_card`, `icbc_debit_card`.

The native Excel reader adapts the CCB XLS column contract (currency, combined counterparty, attached narrative). CMBC debit and ICBC debit field names were also adapted for Excel tables containing those fields. Those two upstream modules read PDF; their PDF implementation is NOT integrated. CMBC credit-card field identification is used only to reject credit-card statements in the deposit reconciliation workflow, whose sign convention differs.

This is a field-level adaptation, not a bundled Python package or a claim of complete upstream compatibility. No PDF, EML or screenshot extraction is provided. New CMBC regression cases are synthetic; no real CMBC workbook was available. Combined account/name cells are retained verbatim. Direction remains determined by structured money/flag columns; conflicts are rejected.
