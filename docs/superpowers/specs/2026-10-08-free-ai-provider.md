# 默认免费 AI 与 Flash 备用（2026-10-08）

用户要求：所有 AI 功能默认使用所提供的 OpenRouter API，仅免费模型；替换 DeepSeek 密钥且只允许 Flash，作为收费备用。

已在本机 AppData/config 分开保存两个服务配置，当前 ai_config 选择 OpenRouter。密钥不进入源码、报告或便携包。设置界面可切换两套服务，地址与模型锁定；保存后对银行、发票、旧语义匹配、知识图谱实体抽取及连接测试统一生效。

所有生产 AI HTTP 请求收敛到 ai_provider::send_chat。OpenRouter 查询官方模型目录并缓存5分钟，筛选 :free、所有已声明价格字段为0、具备工具/JSON等请求参数能力且估算上下文容量足够的模型；排除 DeepSeek 模型，避免免费路由绕过用户的 Flash 限制。取最多3个候选交给 OpenRouter fallback，增加零单价 provider 上限与 require_parameters。模型列表失败或没有合格模型时终止，不截断原表、不切付费服务。

界面的 openrouter/free 是自动免费选择配置标识；实际请求为动态筛选的明确免费模型ID列表，不直接使用随机免费路由（避免选到非Flash DeepSeek）。DeepSeek只允许官方端点及 deepseek-flash，关闭思考模式以降低开销。旧 deepseek-chat 配置加载时转为 Flash。切换收费备用需要在设置中选择并保存，不因免费限流自动收费。

修复旧AI入口重复拼接/v1；实体抽取现从Chat Completions信封的choices/message/content解析。

验证：
- 官方DeepSeek模型接口认证成功，返回deepseek-flash。
- OpenRouter key接口认证成功，当前报告每日50次免费请求限额（状态会变化）。
- 合成数据真实工具往返：OpenRouter首轮nvidia/nemotron-3-ultra-550b-a55b:free、最终dots-studio/dots-3-note-preview:free，准确返回6000+4000=10000分，最终响应cost=0。
- 同样工具往返DeepSeek两轮均deepseek-flash，成功。
- 没有将用户财务原表提交给新服务进行全量对账质量测试，连接成功不代表全部财务匹配结果正确。
- 银行20项、发票11项常规回归通过；费用/端点/能力筛选测试通过。
- 浏览器（模拟IPC、合成密钥）验证服务切换、分开保存密钥、恢复OpenRouter默认；截图output/playwright/ai-provider-free.png。并非原生EXE端到端财务核对测试。

免费模型供应、平台限流与每日额度由OpenRouter控制，无法承诺永久或无限可用。24轮上限和停滞检测仍生效。

官方资料：
https://openrouter.ai/docs/guides/routing/routers/free-router
https://openrouter.ai/docs/api_reference/limits
https://api-docs.deepseek.com/quick_start/pricing/
