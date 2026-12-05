use app_lib::decision_council::engine;

#[tokio::test]
async fn smoke_engine_sink() {
    let sink = engine::Sink::Noop;
    // 触发 AppHandle 变体被引用（编译期需要 tauri 类型）
    let _app_variant_size = std::mem::size_of_val(&sink);
    assert_eq!(_app_variant_size, std::mem::size_of::<engine::Sink>());
}
