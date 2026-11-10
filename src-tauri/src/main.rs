// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(not(debug_assertions), not(test), not(feature = "custom-protocol")))]
compile_error!("Release 构建必须启用 custom-protocol：请使用 scripts/build-portable.ps1");

fn main() {
  app_lib::run();
}
