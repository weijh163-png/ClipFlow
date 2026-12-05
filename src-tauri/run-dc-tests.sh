#!/bin/bash
# 运行决策委员会测试：构建 → 嵌入 comctl32 v6 清单（否则引用 tauri 类型的
# 集成测试二进制会因 TaskDialogIndirect 入口点缺失而无法加载）→ 执行。
# 用法：run-dc-tests.sh [传给测试二进制的参数，如 -- --ignored --nocapture]
set -e
cd "$(dirname "$0")/.."
MANIFEST="src-tauri/tests/comctl32-v6.manifest"
MT="/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/mt.exe"
OUT=$(cargo test --manifest-path src-tauri/Cargo.toml --test dc_v61 --no-run 2>&1)
TESTEXE=$(echo "$OUT" | grep -oE "src-tauri\\\\target\\\\debug\\\\deps\\\\dc_v61-[a-f0-9]+\.exe" | head -1 | tr '\\' '/')
if [ -z "$TESTEXE" ]; then echo "$OUT"; exit 1; fi
"$MT" -manifest "$MANIFEST" -outputresource:"$(cygpath -w "$TESTEXE");#1" > /dev/null
# 允许直接以 `-- --ignored --nocapture` 调用：去掉首个裸 `--`，否则它会被
# 测试框架当成参数终止符，后面的 --ignored 会被误当作名称过滤器。
if [ "${1:-}" = "--" ]; then shift; fi
exec "./$TESTEXE" "$@"
