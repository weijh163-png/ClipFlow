# czsc-core (trimmed) — attribution

Source: https://github.com/waditu/czsc (crate `czsc-core` 1.0.3)
License: MIT, Copyright (c) zengbin93

This directory is a local trimmed copy for 财务小秘书. Changes vs upstream:

1. Removed the `polars` dependency (used upstream only for DataFrame import/export and the Position module).
2. Removed the `python` / `pyo3` bindings and the Position / Event / Signal / Operate / State trading modules.
3. Removed the `format_standard_kline` helper (DataFrame -> RawBar) and upstream tests that depended on polars.
4. Kept the price-structure core source (CZSC analyzer, FX, BI, ZS, include handling) and default parameters unchanged.

No change to the structure-recognition logic.
