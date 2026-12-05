#[cfg(test)]
mod ai_log_tests {
    use crate::ai_db;

    #[test]
    fn test_ai_logs() {
        ai_db::ensure_ai_tables().expect("init failed");
        let conn = ai_db::get_ai_conn().expect("conn failed");
        conn.execute("DELETE FROM ai_logs", []).ok();

        // 写入测试日志
        ai_db::log("INFO", "test", "测试INFO日志");
        ai_db::log("WARN", "test", "测试WARN日志");
        ai_db::log("ERROR", "test", "测试ERROR日志");
        ai_db::log("INFO", "connection", "连接成功");
        ai_db::log("INFO", "a1_match", "A1匹配命中3条");

        // 查询
        let logs = ai_db::get_logs(10).expect("get_logs failed");
        assert_eq!(logs.len(), 5, "应有5条日志");
        assert_eq!(logs[0].level, "INFO");
        assert_eq!(logs[0].module, "a1_match");
        println!("✅ ai_logs 验证通过: {} 条", logs.len());
        for l in &logs {
            println!("  [{}] {} - {}", l.level, l.module, l.message);
        }
    }
}
