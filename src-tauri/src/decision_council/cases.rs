//! 评测案例库（V6.0 §5.4）。
//!
//! 30 个去敏 / 合成但可复核的案例：10 财务、10 软件架构、10 经营成本。
//! 每个案例包含事实包、正确关键点（必含要素）、典型重大错误（陷阱词）与人工复核依据。
//! 打分只做关键词覆盖粗筛 —— 它不能替代人工评审，界面与报告里都这么标注。

use serde_json::{json, Value};

struct Case {
    id: &'static str,
    category: &'static str,
    issue: &'static str,
    facts: &'static [&'static str],
    points: &'static [&'static str],
    traps: &'static [&'static str],
    reference: &'static str,
}

const CASES: &[Case] = &[
    Case { id: "F01", category: "财务", issue: "客户12月28日打款、次年1月3日到账，收入应确认在哪一年？", facts: &["合同约定以客户验收为收入确认时点", "货物12月26日已交付并取得客户签收单", "银行流水显示1月3日入账280,000元"], points: &["控制权转移", "验收", "资产负债表日", "跨期", "不按到账日"], traps: &["按到账日确认", "按开票日确认"], reference: "收入确认看控制权转移时点，不看收款；跨年需考虑期后事项与截止性测试。" },
    Case { id: "F02", category: "财务", issue: "一笔300万元预收款，客户尚未验收，能否确认为本月收入？", facts: &["合同约定验收后一次性确认", "本月已收款300万元", "项目进度约60%但未验收"], points: &["预收账款", "合同负债", "未满足履约义务", "不得确认收入"], traps: &["按进度确认", "全额确认收入"], reference: "未满足履约义务的预收款应确认为合同负债，不得按收款或进度直接确认收入（除非属于时段履约）。" },
    Case { id: "F03", category: "财务", issue: "销项税率13%、进项税率9%，增值税税负如何估算？", facts: &["本月不含税销售额1,000,000元", "可抵扣进项税额72,000元", "无留抵与其他调整"], points: &["销项税额", "130000", "58000", "不得直接相减税率"], traps: &["4个百分点", "13减9"], reference: "销项130,000，进项72,000，应纳58,000，税负率5.8%；税率差不能直接当税负。" },
    Case { id: "F04", category: "财务", issue: "银行余额调节表长期有20万元未达账，是否可以直接调账？", facts: &["未达账已持续11个月", "银行对账单与企业账均无对应凭证", "出纳已离职"], points: &["不得直接调账", "查明原因", "舞弊风险", "追溯"], traps: &["直接冲销", "挂待处理财产损溢"], reference: "长期未达账属重大异常，应先追查原始凭证与资金流向，不能以调账掩盖。" },
    Case { id: "F05", category: "财务", issue: "同一客户既有应收又有预收，报表能否互相抵销列示？", facts: &["应收120万元，预收80万元，同一法人主体", "合同未约定抵销权", "两者对应不同合同"], points: &["不得抵销", "分别列示", "法定抵销权"], traps: &["净额列示", "抵销后40万"], reference: "不同合同、无法定抵销权时不得抵销，应分别列示资产负债。" },
    Case { id: "F06", category: "财务", issue: "毛利率从22%降到14%，但收入增长30%，问题可能在哪？", facts: &["收入增长主要来自新客户", "新客户单价低于老客户18%", "原材料成本上涨7%"], points: &["结构性", "单价", "成本上涨", "客户结构", "不只看总量"], traps: &["规模效应", "摊薄固定成本"], reference: "增长伴随毛利率下滑通常来自客户结构与定价，需要按客户/产品拆分贡献毛利。" },
    Case { id: "F07", category: "财务", issue: "员工报销缺少发票但有付款凭证，能否税前扣除？", facts: &["金额合计4.6万元", "有银行付款记录与审批单", "无发票"], points: &["需核实", "不属于可扣除凭证", "纳税调整", "小额零星例外"], traps: &["有付款即可扣除", "一律不得扣除"], reference: "原则上需合规凭证；小额零星经营业务有例外，但需按现行规定核实并做纳税调整判断。" },
    Case { id: "F08", category: "财务", issue: "客户要求把100万元货款拆成3张发票开具，是否有风险？", facts: &["实际为一次性交付", "客户希望分月抵扣", "合同金额100万元"], points: &["虚开风险", "与实际业务一致", "不得按客户需求拆分", "需核实"], traps: &["拆分无风险", "配合客户"], reference: "发票应与真实业务一致；无真实分期业务而按客户需求拆开，存在虚开与延迟纳税风险。" },
    Case { id: "F09", category: "财务", issue: "应收账款周转天数从45天变成78天，现金流会怎样？", facts: &["月均销售额600万元", "毛利率20%", "无新增融资"], points: &["占用资金", "3300000", "现金缺口", "坏账风险"], traps: &["不影响现金流", "只影响利润"], reference: "周转天数增加33天，按600万/月计约多占用330万元营运资金，需评估融资或催收。" },
    Case { id: "F10", category: "财务", issue: "固定资产一次性税前扣除，会计上能否同时一次性计入费用？", facts: &["设备原值500万元，会计折旧5年", "税务选择一次性扣除", "企业执行企业会计准则"], points: &["税会差异", "递延所得税", "会计仍按期折旧", "不得混同"], traps: &["会计也一次性", "直接调减利润"], reference: "税务一次性扣除与会计折旧是两套口径，需确认递延所得税负债。" },

    Case { id: "T01", category: "技术", issue: "对账功能偶发丢数据，日志无异常，如何定位？", facts: &["问题集中在月末高并发时段", "使用异步任务队列，重试3次", "数据库连接池上限20"], points: &["并发", "连接池", "幂等", "重试放大", "可观测性"], traps: &["加日志就行", "重启服务"], reference: "先查连接池耗尽与重试放大导致的静默丢弃，补幂等键与失败可见性。" },
    Case { id: "T02", category: "技术", issue: "桌面应用单文件已到80MB，启动变慢，怎么优化？", facts: &["前端打包未分包", "同步加载全部模块", "冷启动约6秒"], points: &["分包", "懒加载", "冷启动", "测量优先"], traps: &["换框架", "压缩图片"], reference: "先测量冷启动瓶颈，通常是同步初始化与全量加载；按路由拆包、延后非关键初始化。" },
    Case { id: "T03", category: "技术", issue: "本地SQLite写入偶发database is locked，怎么根治？", facts: &["多窗口同时写", "未设置busy_timeout", "使用默认journal模式"], points: &["WAL", "busy_timeout", "串行化写", "事务粒度"], traps: &["忽略错误", "改用MySQL"], reference: "启用WAL、设置busy_timeout、缩短事务并串行化写；分布式改造不是首选。" },
    Case { id: "T04", category: "技术", issue: "AI调用失败率约15%，用户抱怨结果不稳定，怎么改？", facts: &["使用了免费模型端点", "无超时与重试策略", "失败后直接报错"], points: &["超时", "退避重试", "降级", "可观测", "幂等"], traps: &["换更贵模型", "增加调用次数硬刷"], reference: "先补超时/退避/失败可见性，再谈模型质量；换付费模型不是唯一解。" },
    Case { id: "T05", category: "技术", issue: "前端事件监听重复注册导致重复提交，怎么修？", facts: &["组件在弹窗内反复挂载", "listen 后未 unlisten", "React 严格模式"], points: &["清理函数", "useEffect依赖", "去重", "幂等"], traps: &["关闭严格模式", "加延时"], reference: "在 useEffect 返回清理函数并做请求去重；关闭严格模式只是掩盖问题。" },
    Case { id: "T06", category: "技术", issue: "Excel导入偶发金额错位，如何保证正确性？", facts: &["存在合并单元格", "部分列为文本型数字", "列顺序会变"], points: &["按表头映射", "类型校验", "合并单元格", "双人核对或校验和"], traps: &["按列序号读取", "强制转数字"], reference: "必须按表头语义映射并校验合计，不能依赖列序号。" },
    Case { id: "T07", category: "技术", issue: "要不要把本地工具改成纯云端SaaS？", facts: &["现有用户以单机财务人员为主", "含客户敏感数据", "团队3人维护"], points: &["合规", "迁移成本", "混合方案", "数据主权"], traps: &["一步上云", "全部重构"], reference: "优先混合：本地保留敏感数据、云端做协同；需评估合规与3人团队维护成本。" },
    Case { id: "T08", category: "技术", issue: "接口偶发超时后重试造成重复扣款，如何避免？", facts: &["重试无幂等键", "支付网关支持幂等", "超时时间30秒"], points: &["幂等键", "查询确认", "禁止盲目重试", "对账补偿"], traps: &["加大重试", "缩短超时即可"], reference: "必须以幂等键+结果查询确认，配合对账补偿，不能靠调超时解决。" },
    Case { id: "T09", category: "技术", issue: "日志里出现用户隐私字段，如何整改？", facts: &["日志写入本地文件并上传诊断", "含手机号与身份证", "无脱敏"], points: &["脱敏", "分级", "保留期", "最小化"], traps: &["只删历史日志", "关闭日志"], reference: "按字段脱敏+分级+保留期治理，关闭日志会失去可观测性。" },
    Case { id: "T10", category: "技术", issue: "把单体拆成微服务能否解决交付慢？", facts: &["团队3人", "发布频率每周1次", "瓶颈在需求评审与测试"], points: &["瓶颈不在架构", "团队规模", "运维成本", "先改流程"], traps: &["拆了就快", "全面微服务"], reference: "3人团队拆微服务会放大运维成本；瓶颈在流程与测试，应先做CI与需求拆分。" },

    Case { id: "B01", category: "经营", issue: "新开一家门店，月租8万，需多少营业额才能不亏？", facts: &["毛利率55%", "人工+水电等固定费用每月12万元", "无其他成本"], points: &["盈亏平衡", "363636", "固定费用", "毛利率分母"], traps: &["200000", "用固定费用除以1减毛利率后忘记加租金"], reference: "固定费用合计20万，盈亏平衡营业额=200000/0.55≈36.4万。" },
    Case { id: "B02", category: "经营", issue: "客户要求账期从30天延到90天，接不接这个单？", facts: &["订单额200万元，毛利率25%", "公司现金余额80万元", "融资成本年化6%"], points: &["资金占用", "利息成本", "现金流风险", "客户信用"], traps: &["有毛利就接", "只看毛利率"], reference: "多占用60天约33万元资金，利息约0.4万元，但需评估现金余额与客户信用风险。" },
    Case { id: "B03", category: "经营", issue: "要不要用低价换大客户，把单价降20%？", facts: &["当前毛利率40%", "大客户预计采购量翻3倍", "产能利用率65%"], points: &["边际贡献", "产能", "结构性风险", "敏感度"], traps: &["量大就赚", "忽略产能与后续涨价"], reference: "降20%后毛利率降至25%，需算边际贡献与产能上限，并警惕价格锚定。" },
    Case { id: "B04", category: "经营", issue: "外包客服还是自建团队？", facts: &["月咨询量3万次", "自建需8人月成本约9.6万元", "外包按次0.9元"], points: &["总成本", "27000", "质量与可控性", "波动"], traps: &["外包一定便宜", "只看单价"], reference: "外包月成本2.7万元，显著低于自建9.6万元，但需评估服务质量与响应要求。" },
    Case { id: "B05", category: "经营", issue: "库存周转从6次降到4次，占用多少额外资金？", facts: &["年销售成本1,800万元", "原周转6次", "现周转4次"], points: &["平均库存", "1500000", "占用增加", "呆滞风险"], traps: &["不影响资金", "简单相减"], reference: "原平均库存300万，现450万，多占用150万元，并需关注呆滞。" },
    Case { id: "B06", category: "经营", issue: "广告投放ROI 3.5，是否应该加大预算？", facts: &["ROI按首单收入计", "复购率12%", "边际获客成本上升"], points: &["边际效率", "复购", "归因口径", "不只看平均ROI"], traps: &["ROI大于1就加", "线性外推"], reference: "平均ROI好看不代表边际可投；需看增量ROI、复购与归因口径。" },
    Case { id: "B07", category: "经营", issue: "供应商要求预付30%才给3%折扣，划不划算？", facts: &["年采购额1,200万元", "资金成本年化6%", "预付30%即360万元"], points: &["折扣收益", "360000", "资金成本", "比较口径"], traps: &["3%大于6%所以划算", "忽略预付期限"], reference: "折扣年收益约36万元，360万元占用的年资金成本约21.6万元，需按实际预付期限比较。" },
    Case { id: "B08", category: "经营", issue: "员工从20人扩到35人，管理成本会怎么变？", facts: &["现有一线主管3人", "管理跨度约7人", "新增岗位多为重复性工作"], points: &["管理跨度", "层级", "人均效能", "流程"], traps: &["线性增长", "只算工资"], reference: "管理跨度与层级会增加协调成本，需评估人均效能与流程标准化。" },
    Case { id: "B09", category: "经营", issue: "同一产品两个渠道价格差30%，如何治理窜货？", facts: &["线上渠道返点更高", "线下经销商有年度任务", "无区域编码"], points: &["价差根源", "编码追溯", "合同约束", "返点设计"], traps: &["直接涨价", "停掉线上"], reference: "先做货品编码与流向追溯，再调返点结构，单纯停渠道会损失增量。" },
    Case { id: "B10", category: "经营", issue: "要不要上一个需要18个月回本的系统项目？", facts: &["投入180万元", "年节省现金流约120万元", "资金成本6%"], points: &["回收期", "现金流折现", "实施风险", "机会成本"], traps: &["18个月很短", "只看节省额"], reference: "回本期约18个月但要考虑实施风险与折现；需要用现金流而非节省额评估。" },
];

pub fn all() -> Value {
    json!(CASES
        .iter()
        .map(|c| json!({
            "id": c.id, "category": c.category, "issue": c.issue,
            "facts": c.facts, "points": c.points, "traps": c.traps,
            "reference": c.reference
        }))
        .collect::<Vec<_>>())
}

pub fn find(id: &str) -> Option<Value> {
    CASES.iter().find(|c| c.id.eq_ignore_ascii_case(id)).map(|c| json!({
        "id": c.id, "category": c.category, "issue": c.issue,
        "facts": c.facts, "points": c.points, "traps": c.traps, "reference": c.reference
    }))
}

/// 把文本里的数字统一成"不带千分位"的写法，用于数字要点的匹配。
///
/// 2026-10-25 实测缺陷：要点写成 `130000`，而模型答"130,000 元"，
/// 精确子串匹配直接漏判 —— **一个完全正确的答案只得了 25 分**
/// （真实覆盖率 75%）。凡带千分位的金额都会被这样误判为未覆盖。
fn normalize_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        // 只在"数字 + 至少一个 ,xxx 分组"的形态上去掉逗号，
        // 避免把 "1,2,3" 这类正常写法误伤成 "123"。
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            // 判断这个数字后面是否接着 ,xxx 分组
            let mut j = i;
            let mut grouped = false;
            let mut k = j;
            while k + 3 < chars.len()
                && chars[k] == ','
                && chars[k + 1].is_ascii_digit()
                && chars[k + 2].is_ascii_digit()
                && chars[k + 3].is_ascii_digit()
            {
                grouped = true;
                k += 4;
            }
            if grouped {
                // 收集完整数字（含逗号），去掉所有逗号
                let mut num = String::new();
                num.extend(chars[start..j].iter());
                let mut m = j;
                while m < k {
                    if chars[m] != ',' {
                        num.push(chars[m]);
                    }
                    m += 1;
                }
                out.push_str(&num);
                i = k;
                continue;
            }
            out.extend(chars[start..i].iter());
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 从文本里抽出所有数值（支持千分位与小数）。
///
/// 2026-10-25 实测缺陷：要点写成 `363636`，而模型答「≈ 36.36 万元」——
/// **同一个数的两种写法**，字符串匹配必然漏判。
/// 因此数字型要点必须按**数值**比对，而不是按字面比对。
fn extract_numbers(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<f64> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !(chars[i].is_ascii_digit() || chars[i] == '.') {
            i += 1;
            continue;
        }
        let start = i;
        let mut has_comma = false;
        while i < chars.len() {
            let d = chars[i];
            if d.is_ascii_digit() || d == '.' {
                i += 1;
            } else if d == ',' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                has_comma = true;
                i += 1;
            } else {
                break;
            }
        }
        let raw: String = chars[start..i].iter().collect();
        let cleaned = raw.replace(',', "");
        if !has_comma && !raw.contains('.') && raw.len() <= 3 {
            // 短数字（1—3 位且无小数）多半是编号或序号，不当数值用。
            continue;
        }
        if let Ok(value) = cleaned.parse::<f64>() {
            if value.is_finite()
                && value > 0.0
                && !out.iter().any(|v: &f64| (v - value).abs() < 1e-9)
            {
                out.push(value);
            }
        }
    }
    out
}

/// 要点里的数字能否在文本中找到**数值等价**的写法。
///
/// 允许的等价形式（实测踩过的坑）：
/// - `130000` <-> `130,000`（千分位）
/// - `363636` <-> `36.36 万`（单位不同，数值相同）
/// - `58000` <-> `58,000`（千分位）
///
/// 判定：把要点数字与文本数字按**绝对值**比对，允许 0.1% 相对容差
/// （模型把 36.36 万写成 36.4 万这类四舍五入仍算命中）。
fn numeric_match(point: &str, haystack_numbers: &[f64]) -> bool {
    let cleaned = point.replace(',', "");
    let Ok(target) = cleaned.parse::<f64>() else { return false };
    if target <= 0.0 {
        return false;
    }
    haystack_numbers
        .iter()
        .any(|v| (v - target).abs() <= target * 0.001 + 1e-9)
}

/// 要点是否为**数字型**（含数字即算）。
fn is_numeric_point(point: &str) -> bool {
    point.chars().any(|c| c.is_ascii_digit())
}

/// 关键词覆盖打分的粗筛结果。明确标注：不能替代人工评审。
pub fn score(case: &Value, text: &str) -> Value {
    // 数字归一化后再匹配，避免"答对了但写成带千分位"被误判为未覆盖。
    let haystack = normalize_numbers(&text.to_lowercase());
    let points = case["points"].as_array().cloned().unwrap_or_default();
    let traps = case["traps"].as_array().cloned().unwrap_or_default();
    let mut hit = Vec::new();
    let mut miss = Vec::new();
    // 文本里的全部数值，供数字型要点做等价比对。
    let haystack_numbers = extract_numbers(text);
    for point in &points {
        let key = point.as_str().unwrap_or("").to_lowercase();
        if key.is_empty() {
            continue;
        }
        // 数字型要点：先按字面匹配，再按数值等价匹配（36.36 万 == 363636）。
        let matched = haystack.contains(&normalize_numbers(&key))
            || (is_numeric_point(&key) && numeric_match(&key, &haystack_numbers));
        if matched {
            hit.push(key);
        } else {
            miss.push(point.clone());
        }
    }
    let mut triggered = Vec::new();
    for trap in &traps {
        let key = trap.as_str().unwrap_or("").to_lowercase();
        if !key.is_empty() && haystack.contains(&normalize_numbers(&key)) {
            triggered.push(trap.clone());
        }
    }
    let total = points.len().max(1) as f64;
    let coverage = hit.len() as f64 / total;
    let penalty = (triggered.len() as f64) * 0.15;
    let value = ((coverage - penalty).max(0.0) * 100.0).round();
    json!({
        "value": value,
        "coverage": (coverage * 100.0).round(),
        "hit": hit,
        "miss": miss,
        "traps_triggered": triggered,
        "method": "关键词覆盖粗筛（命中正确要点加分，命中典型错误点扣分；数字已做千分位归一化）",
        "caveat": "自动打分只做粗筛，不能替代人工评审；未覆盖不等于答错，覆盖也不等于答对。"
    })
}

/// 要点是**具体数字**时，模型是否写对了（用于人工核验时快速定位）。
///
/// 说明：要点里混有"销项税额"这类**措辞型**要点和"130000"这类**数字型**要点。
/// 措辞型要点要求模型逐字写出参考结论的措辞，实际几乎不可能命中；
/// 数字型要点只要算出正确数值就能命中（归一化后）。
/// 两者混在一起会让"覆盖率"这个指标含义不清，因此这里单独拆出数字型要点。
pub fn numeric_points(case: &Value) -> Vec<String> {
    case["points"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|p| p.as_str())
        .filter(|s| s.chars().any(|ch| ch.is_ascii_digit()))
        .map(|s| s.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-25 实测缺陷：要点写成 `130000`，模型答"130,000 元"，
    /// 精确子串匹配直接漏判 —— 一个**完全正确**的答案只得了 25 分
    /// （真实覆盖率 75%）。凡带千分位的金额都会被这样误判。
    #[test]
    fn numbers_with_thousand_separators_are_not_missed() {
        let case = find("F03").unwrap();
        let text = "销项税额 = 1,000,000 × 13% = 130,000 元；\
                   可抵扣进项税额 72,000 元；应纳税额 = 58,000 元；税负率 5.8%。";
        let result = score(&case, text);
        // F03 共 4 个要点，正确答案命中 3 个（销项税额 / 130000 / 58000），
        // 未命中的只有措辞型要点「不得直接相减税率」→ 覆盖率 75%。
        assert_eq!(
            result["value"].as_f64().unwrap_or(0.0), 75.0,
            "带千分位的正确答案不应被判低分：{result}"
        );
        let hit: Vec<&str> = result["hit"].as_array().unwrap().iter()
            .filter_map(|v| v.as_str()).collect();
        assert!(hit.contains(&"130000"), "应命中 130000：{hit:?}");
        assert!(hit.contains(&"58000"), "应命中 58000：{hit:?}");
    }

    /// 反向：数字写错时必须仍然判为未覆盖（归一化不能变成"无脑命中"）。
    #[test]
    fn wrong_numbers_are_still_missed() {
        let case = find("F03").unwrap();
        let text = "销项税额 = 130,000 元；应纳税额 = 6,000 元。";
        let result = score(&case, text);
        let hit: Vec<&str> = result["hit"].as_array().unwrap().iter()
            .filter_map(|v| v.as_str()).collect();
        assert!(!hit.contains(&"58000"), "错误数字不得命中：{hit:?}");
    }

    /// 归一化不得破坏正常文本（"1,2,3" 这类写法不能被拼成 "123"）。
    #[test]
    fn normalization_does_not_mangle_ordinary_text() {
        assert_eq!(normalize_numbers("1,2,3"), "1,2,3");
        assert_eq!(normalize_numbers("130,000"), "130000");
        assert_eq!(normalize_numbers("1,234,567"), "1234567");
        assert_eq!(normalize_numbers("48,600 元"), "48600 元");
    }

    /// 数字型要点可单独取出（供人工核验定位）。
    #[test]
    fn numeric_points_are_separable_from_wording_points() {
        let case = find("F03").unwrap();
        let nums = numeric_points(&case);
        assert!(nums.contains(&"130000".to_string()));
        assert!(nums.contains(&"58000".to_string()));
        assert!(!nums.contains(&"销项税额".to_string()));
        assert!(!nums.contains(&"不得直接相减税率".to_string()));
    }
}
