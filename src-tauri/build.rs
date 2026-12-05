use std::fs;
use std::path::PathBuf;

fn main() {
  tauri_build::build();

  // ── 开源 Skill 资产：编译期嵌入 ──────────────────────────────────
  //
  // 为什么要编译期嵌入而不是运行时读文件：
  // 1) Tauri 的 resource_dir 在开发模式与打包模式下路径不同，运行时解析容易出错；
  // 2) 口令要求「生产版本固定经过检查的 Skill 版本，后续更新可审查、可回退」，
  //    编译期嵌入天然固定，且随二进制一起可回溯；
  // 3) 运行时不从网络下载任何第三方代码（口令 §4 硬约束）。
  //
  // 生成物是一张 `(相对路径, 文件内容)` 表，供 `skill_adapter::loader` 使用。
  emit_skill_index();

  // ── 仅测试目标：嵌入 comctl32 v6 的 manifest ──────────────────────
  //
  // 背景（2026-10-25 实测定位）：
  // `tauri_build::build()` 只给 **bin** 目标注入 manifest，**不给集成测试
  // exe** 注入。而集成测试只要引用到 `tauri::AppHandle` 一类 GUI 类型
  // （例如 `decision_council::engine::Sink`），链接器就会把
  // `comctl32.dll!TaskDialogIndirect` 拉进导入表。
  //
  // 该函数只存在于 **comctl32 v6**（通过 SxS 提供）；系统目录里的
  // `comctl32.dll` 是 v5，**不导出** `TaskDialogIndirect`。
  // 没有 manifest 激活 v6 时，loader 加载 v5 →
  // `STATUS_ENTRYPOINT_NOT_FOUND (0xC0000139)` → 测试进程起不来。
  //
  // 实测证据：`dc_minimal` / `dc_v61` 失败（二进制独有导入 comctl32/dwmapi/
  // gdi32/ole32/oleaut32/user32），而 `dc_v62_history` / `dc_v62_acceptance`
  // 正常（不导入这些 DLL）。
  //
  // `cargo:rustc-link-arg-tests` 只作用于 `tests/` 下的集成测试目标，
  // **不会**影响 bin、lib 或前端构建。
  #[cfg(windows)]
  {
    println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-tests=/MANIFESTINPUT:tests/comctl32-v6.manifest");
  }
}

/// 扫描 `resources/skills/`，生成一张编译期嵌入的 `(相对路径, 全文)` 表。
///
/// 只收录 `.md` 与 `.json`（方法论资产与案例索引），
/// 不收录任何其他类型 —— 避免把可执行脚本或第三方受限文本带进二进制。
fn emit_skill_index() {
  let root = PathBuf::from("resources").join("skills");
  println!("cargo:rerun-if-changed={}", root.display());

  let mut entries: Vec<(String, PathBuf)> = Vec::new();
  collect(&root, &root, &mut entries);
  entries.sort_by(|a, b| a.0.cmp(&b.0));

  let mut out = String::new();
  out.push_str("// 由 build.rs 自动生成，请勿手改。\n");
  out.push_str("// 来源：resources/skills/（审查后的开源 Skill 资产，编译期嵌入）\n");
  out.push_str("/// 全部打包的 Skill 资产：`(相对路径, 全文)`。\n");
  out.push_str("pub static SKILL_FILES: &[(&str, &str)] = &[\n");
  for (rel, abs) in &entries {
    // `include_str!` 的相对路径基准是**生成物所在目录**（OUT_DIR），
    // 不是 build.rs 的工作目录，因此必须写成绝对路径。
    // Windows 下 `canonicalize` 会带 `\\?\` 前缀，`include_str!` 不接受，需去掉。
    let abs_str = abs.display().to_string();
    let abs_str = abs_str.strip_prefix(r"\\?\").unwrap_or(&abs_str).replace('\\', "/");
    out.push_str(&format!("    ({rel:?}, include_str!({abs_str:?})),\n", rel = rel));
  }
  out.push_str("];\n");

  let dest = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("skills_index.rs");
  fs::write(&dest, out).expect("写入 skills_index.rs 失败");

  println!(
    "cargo:warning=已嵌入 {} 个开源 Skill 资产文件",
    entries.len()
  );
}

fn collect(base: &PathBuf, dir: &PathBuf, out: &mut Vec<(String, PathBuf)>) {
  let rd = match fs::read_dir(dir) {
    Ok(v) => v,
    Err(_) => return,
  };
  for entry in rd.flatten() {
    let path = entry.path();
    if path.is_dir() {
      collect(base, &path, out);
      continue;
    }
    let is_ok = path
      .extension()
      .and_then(|e| e.to_str())
      .map(|e| e == "md" || e == "json")
      .unwrap_or(false);
    if !is_ok {
      continue;
    }
    let rel = path
      .strip_prefix(base)
      .unwrap_or(&path)
      .to_string_lossy()
      .replace('\\', "/");
    let abs = match fs::canonicalize(&path) {
      Ok(p) => p,
      Err(_) => continue,
    };
    out.push((rel, abs));
  }
}
