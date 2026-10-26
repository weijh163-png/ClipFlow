#[cfg(test)]
mod ai_path_tests {
    use crate::ai_db;

    #[test]
    fn verify_app_data_path() {
        let dir = ai_db::app_data_dir();
        let db_path = dir.join("ai_match.db");
        let config_path = dir.join("config").join("ai_config.json");

        println!("\n═══ 路径验证 ═══");
        println!("  AppData 目录: {}", dir.display());
        println!("  ai_match.db:  {}", db_path.display());
        println!("  ai_config:    {}", config_path.display());
        println!("  目录存在:     {}", dir.exists());

        // 验证路径不是在 target/ 下
        let path_str = dir.to_string_lossy();
        assert!(!path_str.contains("target"), "路径不应在 target 目录下: {}", path_str);
        println!("  ✅ 路径不在 target 目录下");

        // 验证路径包含 app identifier
        assert!(path_str.contains("xiaomishu") || path_str.contains("com."),
            "路径应包含应用标识: {}", path_str);
        println!("  ✅ 路径包含应用标识");
        println!("═══════════════════\n");
    }
}
