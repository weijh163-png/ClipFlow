use crate::ai_db;
use crate::deepseek_client;
use crate::invoice_db;
use crate::reconciliation::UnmatchedItem;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

// ═══════════════════════════════════════════════════════
//  Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AIRecommendation {
    pub id: String,
    pub rec_type: String, // "alias" | "semantic" | "combo_1n"
    pub confidence: f64,
    pub reasoning: String,
    pub bank_index: usize,
    pub book_indices: Vec<usize>,
    pub bank_summary: String,
    pub book_summaries: Vec<String>,
    pub amount: f64,
    pub diff: f64,
    pub status: String, // "pending" | "accepted" | "rejected"
}

#[derive(Debug, Serialize, Clone)]
pub struct AIResult {
    pub recommendations: Vec<AIRecommendation>,
    pub still_unmatched_book: Vec<UnmatchedItem>,
    pub still_unmatched_bank: Vec<UnmatchedItem>,
    pub stats: AIStats,
}

#[derive(Debug, Serialize, Clone)]
pub struct AIStats {
    pub a1_alias_count: usize,
    pub a2_semantic_count: usize,
    pub a3_combination_count: usize,
    pub total_recommendations: usize,
    pub still_unmatched_book: usize,
    pub still_unmatched_bank: usize,
}

// ═══════════════════════════════════════════════════════
//  A1: SQLite 知识库匹配
// ═══════════════════════════════════════════════════════

fn stage_a1_alias(
    book: &[UnmatchedItem],
    bank: &[UnmatchedItem],
) -> (Vec<AIRecommendation>, HashSet<usize>, HashSet<usize>) {
    let mut recs = Vec::new();
    let mut used_book: HashSet<usize> = HashSet::new();
    let mut used_bank: HashSet<usize> = HashSet::new();

    for (bi, bk) in bank.iter().enumerate() {
        // Extract keywords from bank summary
        let keywords = extract_keywords(&bk.summary);

        for keyword in &keywords {
            // Query summary_aliases
            if let Ok(aliases) = ai_db::query_summary_alias(keyword) {
                for alias in &aliases {
                    // Find matching book item by customer name
                    for (bki, book_item) in book.iter().enumerate() {
                        if used_book.contains(&bki) {
                            continue;
                        }
                        if book_item.direction != bk.direction {
                            continue;
                        }
                        if (book_item.amount - bk.amount).abs() > 1.0 {
                            continue;
                        }
                        if customer_matches(&alias.customer, &book_item.counterparty) {
                            let id = format!("a1-{}-{}", bi, bki);
                            recs.push(AIRecommendation {
                                id,
                                rec_type: "alias".into(),
                                confidence: alias.confidence,
                                reasoning: format!(
                                    "知识库匹配: \"{}\" → \"{}\" (命中{}次)",
                                    keyword, alias.customer, alias.hit_count
                                ),
                                bank_index: bi,
                                book_indices: vec![bki],
                                bank_summary: bk.summary.clone(),
                                book_summaries: vec![book_item.summary.clone()],
                                amount: bk.amount,
                                diff: (book_item.amount - bk.amount).abs(),
                                status: "pending".into(),
                            });
                            used_book.insert(bki);
                            used_bank.insert(bi);
                            break;
                        }
                    }
                    if used_bank.contains(&bi) {
                        break;
                    }
                }
            }
            if used_bank.contains(&bi) {
                break;
            }
        }

        // Also try customer_aliases
        if !used_bank.contains(&bi) && !bk.counterparty.is_empty() {
            if let Ok(entries) = ai_db::query_customer_by_alias(&bk.counterparty) {
                for entry in &entries {
                    for (bki, book_item) in book.iter().enumerate() {
                        if used_book.contains(&bki) {
                            continue;
                        }
                        if book_item.direction != bk.direction {
                            continue;
                        }
                        if (book_item.amount - bk.amount).abs() > 1.0 {
                            continue;
                        }
                        if customer_matches(&entry.customer, &book_item.counterparty) {
                            let id = format!("a1-{}-{}", bi, bki);
                            recs.push(AIRecommendation {
                                id,
                                rec_type: "alias".into(),
                                confidence: 0.85,
                                reasoning: format!(
                                    "客户别名匹配: \"{}\" → \"{}\" (命中{}次)",
                                    bk.counterparty, entry.customer, entry.hit_count
                                ),
                                bank_index: bi,
                                book_indices: vec![bki],
                                bank_summary: bk.summary.clone(),
                                book_summaries: vec![book_item.summary.clone()],
                                amount: bk.amount,
                                diff: (book_item.amount - bk.amount).abs(),
                                status: "pending".into(),
                            });
                            used_book.insert(bki);
                            used_bank.insert(bi);
                            break;
                        }
                    }
                    if used_bank.contains(&bi) {
                        break;
                    }
                }
            }
        }

        // Try FTS search if still unmatched
        if !used_bank.contains(&bi) {
            for keyword in &keywords {
                if let Ok(fts_results) = ai_db::fts_search_summary_alias(keyword) {
                    for alias in &fts_results {
                        for (bki, book_item) in book.iter().enumerate() {
                            if used_book.contains(&bki) {
                                continue;
                            }
                            if book_item.direction != bk.direction {
                                continue;
                            }
                            if (book_item.amount - bk.amount).abs() > 1.0 {
                                continue;
                            }
                            if customer_matches(&alias.customer, &book_item.counterparty) {
                                let id = format!("a1f-{}-{}", bi, bki);
                                recs.push(AIRecommendation {
                                    id,
                                    rec_type: "alias".into(),
                                    confidence: alias.confidence * 0.8, // FTS is less precise
                                    reasoning: format!(
                                        "模糊知识库匹配: \"{}\" ≈ \"{}\" → \"{}\"",
                                        keyword, alias.keyword, alias.customer
                                    ),
                                    bank_index: bi,
                                    book_indices: vec![bki],
                                    bank_summary: bk.summary.clone(),
                                    book_summaries: vec![book_item.summary.clone()],
                                    amount: bk.amount,
                                    diff: (book_item.amount - bk.amount).abs(),
                                    status: "pending".into(),
                                });
                                used_book.insert(bki);
                                used_bank.insert(bi);
                                break;
                            }
                        }
                        if used_bank.contains(&bi) {
                            break;
                        }
                    }
                }
                if used_bank.contains(&bi) {
                    break;
                }
            }
        }

        // Try match_history
        if !used_bank.contains(&bi) {
            if let Ok(history) = ai_db::query_history_customer(&bk.summary) {
                for (customer, avg_conf, cnt) in &history {
                    for (bki, book_item) in book.iter().enumerate() {
                        if used_book.contains(&bki) {
                            continue;
                        }
                        if book_item.direction != bk.direction {
                            continue;
                        }
                        if (book_item.amount - bk.amount).abs() > 1.0 {
                            continue;
                        }
                        if customer_matches(customer, &book_item.counterparty) {
                            let id = format!("a1h-{}-{}", bi, bki);
                            recs.push(AIRecommendation {
                                id,
                                rec_type: "alias".into(),
                                confidence: avg_conf * 0.9,
                                reasoning: format!(
                                    "历史匹配: \"{}\" → \"{}\" (历史{}次)",
                                    bk.summary, customer, cnt
                                ),
                                bank_index: bi,
                                book_indices: vec![bki],
                                bank_summary: bk.summary.clone(),
                                book_summaries: vec![book_item.summary.clone()],
                                amount: bk.amount,
                                diff: (book_item.amount - bk.amount).abs(),
                                status: "pending".into(),
                            });
                            used_book.insert(bki);
                            used_bank.insert(bi);
                            break;
                        }
                    }
                    if used_bank.contains(&bi) {
                        break;
                    }
                }
            }
        }
    }

    (recs, used_book, used_bank)
}

// ═══════════════════════════════════════════════════════
//  A2: DeepSeek 语义匹配
// ═══════════════════════════════════════════════════════

async fn stage_a2_deepseek(
    book: &[UnmatchedItem],
    bank: &[UnmatchedItem],
    used_book: &HashSet<usize>,
    used_bank: &HashSet<usize>,
) -> (Vec<AIRecommendation>, HashSet<usize>, HashSet<usize>) {
    let mut recs = Vec::new();
    let mut new_used_book = HashSet::new();
    let mut new_used_bank = HashSet::new();

    let config = deepseek_client::load_ai_config();
    ai_db::log("INFO", "a2_match", &format!("api_key_length={}", config.api_key.len()));
    if config.api_key.is_empty() {
        ai_db::log("INFO", "a2_match", "skip: API Key 未配置");
        return (recs, new_used_book, new_used_bank);
    }

    // Filter to only unmatched items
    let book_filtered: Vec<(usize, &UnmatchedItem)> = book
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_book.contains(i))
        .collect();
    let bank_filtered: Vec<(usize, &UnmatchedItem)> = bank
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_bank.contains(i))
        .collect();

    ai_db::log("INFO", "a2_match", &format!("remaining: book={}, bank={}", book_filtered.len(), bank_filtered.len()));

    // ─── 诊断: 打印前5条 book ───
    for (idx, &(orig_idx, ref item)) in book_filtered.iter().take(5).enumerate() {
        ai_db::log("INFO", "a2_diag", &format!("book[{}]: orig_idx={}, summary={}, cp={}, amount={}, dir={}",
            idx, orig_idx, item.summary, item.counterparty, item.amount, item.direction));
    }
    // ─── 诊断: 打印前3条 bank ───
    for (idx, &(orig_idx, ref item)) in bank_filtered.iter().take(3).enumerate() {
        ai_db::log("INFO", "a2_diag", &format!("bank[{}]: orig_idx={}, summary={}, cp={}, amount={}, dir={}",
            idx, orig_idx, item.summary, item.counterparty, item.amount, item.direction));
    }

    if book_filtered.is_empty() || bank_filtered.is_empty() {
        ai_db::log("INFO", "a2_match", "skip: book或bank为空");
        return (recs, new_used_book, new_used_bank);
    }

    // Build brief items for the API — 包含原始上下文
    let book_briefs: Vec<deepseek_client::BookItemBrief> = book_filtered
        .iter()
        .map(|(i, item)| deepseek_client::BookItemBrief {
            index: *i,
            date: item.date.clone(),
            amount: item.amount,
            direction: item.direction.clone(),
            summary: item.summary.clone(),
            voucher_no: item.voucher_no.clone(),
            counterparty: item.counterparty.clone(),
            business_tags: item.business_tags.clone(),
            normalized_summary: item.normalized_summary.clone(),
        })
        .collect();

    let bank_briefs: Vec<deepseek_client::BankItemBrief> = bank_filtered
        .iter()
        .map(|(i, item)| deepseek_client::BankItemBrief {
            index: *i,
            date: item.date.clone(),
            amount: item.amount,
            direction: item.direction.clone(),
            summary: item.summary.clone(),
            counterparty: item.counterparty.clone(),
            extracted_remark: item.extracted_remark.clone(),
        })
        .collect();

    // Diagnostic: detailed pair analysis (only direction filter)
    let mut total_pairs = 0usize;
    let mut direction_pass = 0usize;
    let mut direction_filtered = 0usize;

    let mut diag_count = 0usize;
    for &(_, ref bk) in &bank_filtered {
        for &(_, ref book_item) in &book_filtered {
            total_pairs += 1;
            let dir_ok = bk.direction == book_item.direction;
            if !dir_ok {
                direction_filtered += 1;
                if diag_count < 3 {
                    ai_db::log("INFO", "a2_diag", &format!("pair[{}]: REJECT dir bk.dir={} book.dir={} bk.amt={} book.amt={}",
                        diag_count, bk.direction, book_item.direction, bk.amount, book_item.amount));
                    diag_count += 1;
                }
                continue;
            }
            direction_pass += 1;
            if diag_count < 3 {
                ai_db::log("INFO", "a2_diag", &format!("pair[{}]: PASS dir bk.dir={} book.dir={} bk.amt={} book.amt={}",
                    diag_count, bk.direction, book_item.direction, bk.amount, book_item.amount));
                diag_count += 1;
            }
        }
    }
    ai_db::log("INFO", "a2_match", &format!("pairs: total={}, direction_pass={}, direction_filtered={}", total_pairs, direction_pass, direction_filtered));
    ai_db::log("INFO", "a2_match", &format!("send_candidates={}", direction_pass));

// L0 pre-filter: group by amount to reduce API candidates
    let mut amount_groups: HashMap<i64, Vec<usize>> = HashMap::new();
    for (idx, &(_, ref item)) in book_filtered.iter().enumerate() {
        let key = (item.amount * 100.0).round() as i64;
        amount_groups.entry(key).or_default().push(idx);
    }
    let mut bank_groups: HashMap<i64, Vec<usize>> = HashMap::new();
    for (idx, &(_, ref item)) in bank_filtered.iter().enumerate() {
        let key = (item.amount * 100.0).round() as i64;
        bank_groups.entry(key).or_default().push(idx);
    }
    let mut keys: Vec<i64> = amount_groups
        .keys()
        .filter(|k| bank_groups.contains_key(*k))
        .copied()
        .collect();
    keys.sort_unstable();
    ai_db::log("INFO", "a2_match", &format!("L0_amount_filter: groups={}, book_filtered={}, bank_filtered={}", keys.len(), book_filtered.len(), bank_filtered.len()));

    if keys.is_empty() {
        ai_db::log("INFO", "a2_match", "skip: no amount-aligned candidates after L0 filter");
        return (recs, new_used_book, new_used_bank);
    }

    // A2 batch loop: cover large unmatched sets by multiple API calls
    // (each batch ≤ 100 candidates; at most 3 batches), merging results.
    let mut combined_book = used_book.clone();
    let mut combined_bank = used_bank.clone();
    const MAX_BATCHES: usize = 3;
    const BATCH_CAP: usize = 100;
    let mut batch_seq = 0usize;
    let mut ki = 0usize;
    let mut valid_total = 0usize;
    let mut invalid_total = 0usize;

    while batch_seq < MAX_BATCHES && ki < keys.len() {
        let mut book_limited: Vec<deepseek_client::BookItemBrief> = Vec::new();
        let mut bank_limited: Vec<deepseek_client::BankItemBrief> = Vec::new();
        while ki < keys.len() && book_limited.len() < BATCH_CAP && bank_limited.len() < BATCH_CAP {
            let key = keys[ki];
            ki += 1;
            let bpos: Vec<usize> = amount_groups[&key]
                .iter()
                .copied()
                .filter(|&p| !combined_book.contains(&book_filtered[p].0))
                .take(20)
                .collect();
            let kpos: Vec<usize> = bank_groups[&key]
                .iter()
                .copied()
                .filter(|&p| !combined_bank.contains(&bank_filtered[p].0))
                .take(20)
                .collect();
            if bpos.is_empty() || kpos.is_empty() {
                continue;
            }
            for p in bpos {
                if book_limited.len() < BATCH_CAP {
                    book_limited.push(book_briefs[p].clone());
                }
            }
            for p in kpos {
                if bank_limited.len() < BATCH_CAP {
                    bank_limited.push(bank_briefs[p].clone());
                }
            }
        }
        if book_limited.is_empty() || bank_limited.is_empty() {
            break;
        }
        batch_seq += 1;
        ai_db::log("INFO", "a2_match", &format!("deepseek_request: batch={}/{}, book={}, bank={}", batch_seq, MAX_BATCHES, book_limited.len(), bank_limited.len()));

        let a2_start = std::time::Instant::now();
        match deepseek_client::deepseek_match(&config, &book_limited, &bank_limited).await {
            Ok(results) => {
                let latency = a2_start.elapsed().as_millis();
                ai_db::log("INFO", "a2_match", &format!("deepseek_response: batch={}, raw_count={}, latency={}ms", batch_seq, results.len(), latency));
                let mut batch_valid = 0usize;
                let mut batch_invalid = 0usize;
                for result in &results {
                    let bk_idx = result.bank_index;
                    let book_idx = result.book_index;

                    // Validate indices
                    if bk_idx >= bank.len() || book_idx >= book.len() {
                        batch_invalid += 1; continue;
                    }
                    if combined_bank.contains(&bk_idx)
                        || combined_book.contains(&book_idx)
                    {
                        batch_invalid += 1; continue;
                    }

                    let bk = &bank[bk_idx];
                    let book_item = &book[book_idx];

                    // Validate: direction and amount
                    if bk.direction != book_item.direction {
                        batch_invalid += 1; continue;
                    }
                    if (bk.amount - book_item.amount).abs() > 1.0 {
                        batch_invalid += 1; continue;
                    }

                    let id = format!("a2-{}-{}", bk_idx, book_idx);
                    recs.push(AIRecommendation {
                        id,
                        rec_type: "semantic".into(),
                        confidence: result.confidence,
                        reasoning: format!("DeepSeek: {}", result.reason),
                        bank_index: bk_idx,
                        book_indices: vec![book_idx],
                        bank_summary: bk.summary.clone(),
                        book_summaries: vec![book_item.summary.clone()],
                        amount: bk.amount,
                        diff: (bk.amount - book_item.amount).abs(),
                        status: "pending".into(),
                    });
                    batch_valid += 1;
                    new_used_book.insert(book_idx);
                    new_used_bank.insert(bk_idx);
                    combined_book.insert(book_idx);
                    combined_bank.insert(bk_idx);
                }
                valid_total += batch_valid;
                invalid_total += batch_invalid;
                ai_db::log("INFO", "a2_match", &format!("batch_matches={}, batch_invalid={}", batch_valid, batch_invalid));
            }
            Err(e) => {
                log::warn!("[AI] DeepSeek 语义匹配失败(批次{}): {}", batch_seq, e);
                ai_db::log("WARN", "a2_match", &format!("batch_failed: {}", e));
            }
        }
    }
    ai_db::log("INFO", "a2_match", &format!("a2_all_batches: batches={}, valid={}, invalid={}", batch_seq, valid_total, invalid_total));

    (recs, new_used_book, new_used_bank)
}

// ═══════════════════════════════════════════════════════
//  A3: 金额组合匹配 (仅2项组合)
// ═══════════════════════════════════════════════════════

fn stage_a3_combination(
    book: &[UnmatchedItem],
    bank: &[UnmatchedItem],
    used_book: &HashSet<usize>,
    used_bank: &HashSet<usize>,
) -> Vec<AIRecommendation> {
    let mut recs = Vec::new();

    // Collect remaining items by direction
    let remaining_bank: Vec<(usize, &UnmatchedItem)> = bank
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_bank.contains(i))
        .collect();
    let remaining_book: Vec<(usize, &UnmatchedItem)> = book
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_book.contains(i))
        .collect();

    // 1-to-N: one bank item matches multiple book items
    for (bi, bk) in &remaining_bank {
        let target = bk.amount;
        let candidates: Vec<(usize, f64)> = remaining_book
            .iter()
            .filter(|(_, b)| b.direction == bk.direction)
            .map(|(i, b)| (*i, b.amount))
            .collect();

        // 2-item combinations
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let sum = candidates[i].1 + candidates[j].1;
                if (sum - target).abs() <= 1.0 {
                    let idx1 = candidates[i].0;
                    let idx2 = candidates[j].0;
                    // Semantic validation
                    let combo_text = format!(
                        "{} {}",
                        book[idx1].summary, book[idx2].summary
                    );
                    let semantic = semantic_overlap(&bk.summary, &combo_text);
                    if semantic < 0.1 {
                        continue;
                    }
                    let confidence = 0.65 + semantic as f64 * 0.2;
                    let id = format!("a3-{}-{}-{}", bi, idx1, idx2);
                    recs.push(AIRecommendation {
                        id,
                        rec_type: "combo_1n".into(),
                        confidence,
                        reasoning: format!(
                            "拆分付款: 银行¥{:.2} = 企业¥{:.2} + ¥{:.2}",
                            target, book[idx1].amount, book[idx2].amount
                        ),
                        bank_index: *bi,
                        book_indices: vec![idx1, idx2],
                        bank_summary: bk.summary.clone(),
                        book_summaries: vec![book[idx1].summary.clone(), book[idx2].summary.clone()],
                        amount: target,
                        diff: (sum - target).abs(),
                        status: "pending".into(),
                    });
                }
            }
        }
    }

    // N-to-1: multiple bank items match one book item
    for (bki, book_item) in &remaining_book {
        let target = book_item.amount;
        let candidates: Vec<(usize, f64)> = remaining_bank
            .iter()
            .filter(|(_, b)| b.direction == book_item.direction)
            .map(|(i, b)| (*i, b.amount))
            .collect();

        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let sum = candidates[i].1 + candidates[j].1;
                if (sum - target).abs() <= 1.0 {
                    let bi1 = candidates[i].0;
                    let bi2 = candidates[j].0;
                    let combo_text = format!(
                        "{} {}",
                        bank[bi1].summary, bank[bi2].summary
                    );
                    let semantic = semantic_overlap(&book_item.summary, &combo_text);
                    if semantic < 0.1 {
                        continue;
                    }
                    let confidence = 0.60 + semantic as f64 * 0.2;
                    let id = format!("a3n-{}-{}-{}", bki, bi1, bi2);
                    recs.push(AIRecommendation {
                        id,
                        rec_type: "combo_n1".into(),
                        confidence,
                        reasoning: format!(
                            "合并付款: 银行¥{:.2} + ¥{:.2} = 企业¥{:.2}",
                            bank[bi1].amount, bank[bi2].amount, target
                        ),
                        bank_index: bi1, // primary bank index
                        book_indices: vec![*bki],
                        bank_summary: combo_text.clone(),
                        book_summaries: vec![book_item.summary.clone()],
                        amount: target,
                        diff: (sum - target).abs(),
                        status: "pending".into(),
                    });
                }
            }
        }
    }

    recs
}

// ═══════════════════════════════════════════════════════
//  Main Entry: ai_further_match
// ═══════════════════════════════════════════════════════

pub async fn run_ai_match(
    unmatched_book: Vec<UnmatchedItem>,
    unmatched_bank: Vec<UnmatchedItem>,
    session_id: String,
) -> Result<AIResult, String> {
    let mut all_recs = Vec::new();
    let mut all_used_book: HashSet<usize> = HashSet::new();
    let mut all_used_bank: HashSet<usize> = HashSet::new();

    ai_db::log("INFO", "ai_match", &format!("run_ai_match start: book={}, bank={}", unmatched_book.len(), unmatched_bank.len()));

    // A1: SQLite knowledge base matching
    let (a1_recs, a1_used_book, a1_used_bank) =
        stage_a1_alias(&unmatched_book, &unmatched_bank);
    let a1_count = a1_recs.len();
    all_used_book.extend(&a1_used_book);
    all_used_bank.extend(&a1_used_bank);
    all_recs.extend(a1_recs);
    ai_db::log("INFO", "a1_match", &format!("A1 end: hit={}, used_book={}, used_bank={}", a1_count, a1_used_book.len(), a1_used_bank.len()));

    // A2: DeepSeek semantic matching
    let a2_remaining_book = unmatched_book.iter().enumerate().filter(|(i, _)| !all_used_book.contains(i)).count();
    let a2_remaining_bank = unmatched_bank.iter().enumerate().filter(|(i, _)| !all_used_bank.contains(i)).count();
    ai_db::log("INFO", "a2_match", &format!("A2 start: remaining_book={}, remaining_bank={}", a2_remaining_book, a2_remaining_bank));
    let (a2_recs, a2_used_book, a2_used_bank) = stage_a2_deepseek(
        &unmatched_book,
        &unmatched_bank,
        &all_used_book,
        &all_used_bank,
    )
    .await;
    let a2_count = a2_recs.len();
    all_used_book.extend(&a2_used_book);
    all_used_bank.extend(&a2_used_bank);
    all_recs.extend(a2_recs);
    ai_db::log("INFO", "a2_match", &format!("A2 end: hit={}", a2_count));

    // A3: Amount combination matching
    let a3_remaining_book = unmatched_book.iter().enumerate().filter(|(i, _)| !all_used_book.contains(i)).count();
    let a3_remaining_bank = unmatched_bank.iter().enumerate().filter(|(i, _)| !all_used_bank.contains(i)).count();
    ai_db::log("INFO", "a3_match", &format!("A3 start: remaining_book={}, remaining_bank={}", a3_remaining_book, a3_remaining_bank));
    let a3_recs = stage_a3_combination(
        &unmatched_book,
        &unmatched_bank,
        &all_used_book,
        &all_used_bank,
    );
    let a3_count = a3_recs.len();
    // Note: we don't mark combo items as used since they may overlap with A1/A2

    all_recs.extend(a3_recs);
    ai_db::log("INFO", "a3_match", &format!("A3 end: hit={}", a3_count));
    ai_db::log("INFO", "ai_match", &format!("run_ai_match end: total={}, still_unmatched_book={}, still_unmatched_bank={}",
        all_recs.len(),
        unmatched_book.len() - all_used_book.len(),
        unmatched_bank.len() - all_used_bank.len()
    ));

    // Record all recommendations to match_history
    for rec in &all_recs {
        let bk = &unmatched_bank[rec.bank_index];
        let (book_date, book_amount, book_summary, book_voucher, book_counterparty) =
            if !rec.book_indices.is_empty() {
                let b = &unmatched_book[rec.book_indices[0]];
                (
                    Some(b.date.as_str()),
                    Some(b.amount),
                    Some(b.summary.as_str()),
                    Some(b.voucher_no.as_str()),
                    Some(b.counterparty.as_str()),
                )
            } else {
                (None, None, None, None, None)
            };

        let _ = ai_db::insert_match_history(
            &session_id,
            &bk.date,
            bk.amount,
            &bk.direction,
            &bk.summary,
            &bk.counterparty,
            book_date,
            book_amount,
            book_summary,
            book_voucher,
            book_counterparty,
            &rec.rec_type,
            rec.confidence,
            (rec.confidence * 100.0) as i64,
            &rec.reasoning,
            "ai_rec",
        );
    }

    // Build still-unmatched lists
    let still_unmatched_book: Vec<UnmatchedItem> = unmatched_book
        .iter()
        .enumerate()
        .filter(|(i, _)| !all_used_book.contains(i))
        .map(|(_, item)| item.clone())
        .collect();
    let still_unmatched_bank: Vec<UnmatchedItem> = unmatched_bank
        .iter()
        .enumerate()
        .filter(|(i, _)| !all_used_bank.contains(i))
        .map(|(_, item)| item.clone())
        .collect();

    Ok(AIResult {
        recommendations: all_recs.clone(),
        still_unmatched_book: still_unmatched_book.clone(),
        still_unmatched_bank: still_unmatched_bank.clone(),
        stats: AIStats {
            a1_alias_count: a1_count,
            a2_semantic_count: a2_count,
            a3_combination_count: a3_count,
            total_recommendations: all_recs.len(),
            still_unmatched_book: still_unmatched_book.len(),
            still_unmatched_bank: still_unmatched_bank.len(),
        },
    })
}

// ═══════════════════════════════════════════════════════
//  Learning: confirm / reject
// ═══════════════════════════════════════════════════════

pub fn confirm_recommendation(
    rec: &AIRecommendation,
    bank_item: &UnmatchedItem,
    book_items: &[UnmatchedItem],
) -> Result<(), String> {
    validate_confirmation(rec, bank_item, book_items)?;
    // 1. Record to match_history as confirmed
    let (book_date, book_amount, book_summary, book_voucher, book_counterparty) =
        if !book_items.is_empty() {
            let b = &book_items[0];
            (
                Some(b.date.as_str()),
                Some(b.amount),
                Some(b.summary.as_str()),
                Some(b.voucher_no.as_str()),
                Some(b.counterparty.as_str()),
            )
        } else {
            (None, None, None, None, None)
        };

    let source = if rec.rec_type == "semantic" {
        "deepseek"
    } else {
        "manual"
    };

    let match_id = ai_db::insert_match_history(
        "manual",
        &bank_item.date,
        bank_item.amount,
        &bank_item.direction,
        &bank_item.summary,
        &bank_item.counterparty,
        book_date,
        book_amount,
        book_summary,
        book_voucher,
        book_counterparty,
        &rec.rec_type,
        rec.confidence,
        (rec.confidence * 100.0) as i64,
        &rec.reasoning,
        "confirmed",
    )?;

    // 2. Extract keywords and learn
    let keywords = extract_keywords(&bank_item.summary);
    let customer = book_items
        .first()
        .map(|b| b.counterparty.as_str())
        .unwrap_or("");

    if !customer.is_empty() {
        for keyword in &keywords {
            let _ = ai_db::upsert_summary_alias(keyword, customer, source, rec.confidence);
        }
        // Also learn customer alias from bank counterparty
        if !bank_item.counterparty.is_empty() && bank_item.counterparty != customer {
            let _ = ai_db::upsert_customer_alias(customer, &bank_item.counterparty, source);
        }
    }

    // 3. Record feedback
    let _ = ai_db::insert_feedback(match_id, "accept", None, None);

    Ok(())
}

// Non-learnable invariant: AI and feedback may explain a transaction, never
// reinterpret its imported cash-flow direction. Run before any history/learning write.
fn validate_confirmation(rec: &AIRecommendation, bank: &UnmatchedItem, book: &[UnmatchedItem]) -> Result<(), String> {
    if !matches!(bank.direction.as_str(), "in" | "out") || book.is_empty()
        || book.iter().any(|item| item.direction != bank.direction) {
        return Err("禁止核销：原始数据列的收付款方向不一致或缺失。摘要及AI不得改变借贷方向。".into());
    }
    // Legacy combo_n1 stores only one bank index, so it cannot safely consume all legs.
    if rec.rec_type == "combo_n1" {
        return Err("此合并建议缺少完整银行记录索引，不能自动确认。请核对拆分候选中的全部流水。".into());
    }
    if !bank.amount.is_finite() || bank.amount <= 0.0
        || book.iter().any(|item| !item.amount.is_finite() || item.amount <= 0.0)
        || !rec.confidence.is_finite() || !(0.0..=1.0).contains(&rec.confidence) {
        return Err("AI建议包含无效金额或置信度，不能确认".into());
    }
    if rec.book_indices.len() != book.len()
        || rec.book_indices.iter().collect::<HashSet<_>>().len() != book.len()
        || rec.bank_summary != bank.summary
        || rec.book_summaries != book.iter().map(|item| item.summary.clone()).collect::<Vec<_>>() {
        return Err("AI建议与当前明细不一致，请重新分析后确认".into());
    }
    let total: f64 = book.iter().map(|item| (item.amount * 100.0).round()).sum();
    if (total - (bank.amount * 100.0).round()).abs() > 100.0 {
        return Err("AI建议的企业合计与银行金额不符，不能确认".into());
    }
    Ok(())
}

#[cfg(test)]
mod direction_guard_tests {
    use super::*;
    fn item(direction: &str, summary: &str) -> UnmatchedItem {
        UnmatchedItem { date: "2026-09-01".into(), voucher_no: String::new(), summary: summary.into(), amount: 100.0,
            counterparty: String::new(), extracted_remark: String::new(), warn_label: String::new(), direction: direction.into(),
            raw: vec![], business_tags: vec![], normalized_summary: String::new() }
    }
    fn recommendation() -> AIRecommendation {
        AIRecommendation { id: "test".into(), rec_type: "semantic".into(), confidence: 0.99, reasoning: "摘要说支付，应改为支出".into(),
            bank_index: 0, book_indices: vec![0], bank_summary: "银行收款".into(), book_summaries: vec!["拉卡拉支付".into()],
            amount: 100.0, diff: 0.0, status: "pending".into() }
    }
    #[test]
    fn ai_cannot_override_direction_even_with_high_confidence() {
        let rec = recommendation();
        let bank = item("in", "银行收款");
        let book = item("out", "拉卡拉支付");
        assert!(confirm_recommendation(&rec, &bank, &[book.clone()]).unwrap_err().contains("方向"));
        assert_eq!(book.direction, "out");
        assert!(validate_confirmation(&rec, &bank, &[item("in", "拉卡拉支付")]).is_ok());
        assert!(validate_confirmation(&rec, &item("", "银行收款"), &[item("", "拉卡拉支付")]).is_err());
    }
    #[test]
    fn stale_or_incomplete_recommendations_cannot_be_confirmed() {
        let mut rec = recommendation();
        assert!(validate_confirmation(&rec,&item("in","另一笔收款"),&[item("in","拉卡拉支付")]).is_err());
        rec.rec_type = "combo_n1".into();
        assert!(validate_confirmation(&rec,&item("in","银行收款"),&[item("in","拉卡拉支付")]).is_err());
        rec.rec_type = "semantic".into();
        let mut book = item("in","拉卡拉支付"); book.amount = 200.0;
        assert!(validate_confirmation(&rec,&item("in","银行收款"),&[book]).is_err());
    }
    #[test]
    fn empty_customer_never_matches_a_learned_alias() {
        assert!(!customer_matches("供应商", ""));
        assert!(!customer_matches("", "供应商"));
        assert!(!customer_matches("", ""));
    }
}

pub fn reject_recommendation(rec: &AIRecommendation) -> Result<(), String> {
    // Record rejection feedback
    let _ = ai_db::insert_feedback(0, "reject", None, Some(&format!("Rejected: {}", rec.id)));
    Ok(())
}

// ═══════════════════════════════════════════════════════
//  Helpers
// ═══════════════════════════════════════════════════════

fn extract_keywords(summary: &str) -> Vec<String> {
    let chars: Vec<char> = summary.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) {
            let start = i;
            while i < chars.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) {
                i += 1;
            }
            if i - start >= 2 {
                tokens.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    // Filter stop words
    let stop_words = [
        "支付", "缴纳", "发放", "转账", "汇款", "收款", "收到", "付款",
        "公司", "有限", "集团", "账户", "银行", "摘要", "备注",
    ];
    tokens.retain(|t: &String| !stop_words.iter().any(|s| t.contains(s)));
    // Sort by length desc (longer = more specific)
    tokens.sort_by(|a, b| b.len().cmp(&a.len()));
    tokens
}

fn customer_matches(pattern: &str, customer: &str) -> bool {
    if pattern.trim().is_empty() || customer.trim().is_empty() { return false; }
    if pattern == customer {
        return true;
    }
    if pattern.contains(customer) || customer.contains(pattern) {
        return true;
    }
    // Character overlap >= 60%
    let pattern_chars: HashSet<char> = pattern.chars().filter(|c| !c.is_ascii()).collect();
    let customer_chars: HashSet<char> = customer.chars().filter(|c| !c.is_ascii()).collect();
    if pattern_chars.is_empty() || customer_chars.is_empty() {
        return false;
    }
    let overlap = pattern_chars.intersection(&customer_chars).count();
    let total = pattern_chars.len().max(customer_chars.len());
    overlap as f64 / total as f64 >= 0.6
}

fn semantic_overlap(text1: &str, text2: &str) -> f32 {
    let chars1: Vec<char> = text1.chars().collect();
    let mut tokens1 = Vec::new();
    let mut i = 0;
    while i < chars1.len() {
        if ('\u{4e00}'..='\u{9fff}').contains(&chars1[i]) {
            let start = i;
            while i < chars1.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars1[i]) {
                i += 1;
            }
            if i - start >= 2 {
                tokens1.push(chars1[start..i].iter().collect::<String>());
            }
        } else {
            i += 1;
        }
    }
    if tokens1.is_empty() {
        return 0.5;
    }
    let hits = tokens1
        .iter()
        .filter(|t| text2.contains(t.as_str()))
        .count();
    hits as f32 / tokens1.len() as f32
}

// ═══════════════════════════════════════════════════════
//  Tauri Commands
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub async fn ai_further_match(
    unmatched_book: Vec<UnmatchedItem>,
    unmatched_bank: Vec<UnmatchedItem>,
) -> Result<AIResult, String> {
    ai_db::log("INFO", "ai_match", &format!("ai_further_match entered: book={}, bank={}", unmatched_book.len(), unmatched_bank.len()));
    let session_id = uuid::Uuid::new_v4().to_string();
    let result = run_ai_match(unmatched_book, unmatched_bank, session_id).await;
    match &result {
        Ok(r) => {
            if r.recommendations.is_empty() {
                ai_db::log("WARN", "ai_match", &format!("no_recommendations_generated: still_unmatched_book={}, still_unmatched_bank={}", r.stats.still_unmatched_book, r.stats.still_unmatched_bank));
            } else {
                ai_db::log("INFO", "ai_match", &format!("ai_further_match done: total_recommendations={}", r.recommendations.len()));
            }
        }
        Err(e) => {
            ai_db::log("ERROR", "ai_match", &format!("ai_further_match failed: {}", e));
        }
    }
    result
}

#[tauri::command]
pub async fn ai_confirm_match(
    recommendation: AIRecommendation,
    bank_item: UnmatchedItem,
    book_items: Vec<UnmatchedItem>,
) -> Result<(), String> {
    confirm_recommendation(&recommendation, &bank_item, &book_items)
}

#[tauri::command]
pub async fn ai_reject_match(recommendation: AIRecommendation) -> Result<(), String> {
    reject_recommendation(&recommendation)
}

#[tauri::command]
pub async fn ai_load_config() -> Result<deepseek_client::AIConfig, String> {
    Ok(deepseek_client::load_ai_config())
}

#[tauri::command]
pub async fn ai_save_config(config: deepseek_client::AIConfig) -> Result<(), String> {
    deepseek_client::save_ai_config(&config)
}

#[tauri::command]
pub async fn ai_get_stats() -> Result<serde_json::Value, String> {
    ai_db::get_ai_stats()
}

#[tauri::command]
pub async fn ai_test_connection() -> Result<deepseek_client::TestConnectionResult, String> {
    let config = deepseek_client::load_ai_config();
    let result = deepseek_client::test_connection(&config).await;
    if result.success {
        ai_db::log("INFO", "connection", &format!("连接成功: model={}, latency={}ms",
            result.model.as_deref().unwrap_or("?"), result.latency_ms.unwrap_or(0)));
    } else {
        ai_db::log("ERROR", "connection", &format!("连接失败: {}", result.error.as_deref().unwrap_or("unknown")));
    }
    Ok(result)
}

#[tauri::command]
pub async fn ai_get_logs(limit: Option<i64>) -> Result<Vec<ai_db::LogEntry>, String> {
    ai_db::get_logs(limit.unwrap_or(200))
}

#[tauri::command]
pub async fn ai_write_log(level: String, module: String, message: String) -> Result<(), String> {
    ai_db::log(&level, &module, &message);
    Ok(())
}

// ═══════════════════════════════════════════════════════
//  Invoice Recon AI Adapters
// ═══════════════════════════════════════════════════════

fn invoice_to_unmatched(inv: &invoice_db::Invoice) -> UnmatchedItem {
    UnmatchedItem {
        date: inv.date.clone(), voucher_no: inv.invoice_no.clone(),
        summary: inv.summary.clone(), amount: inv.amount,
        counterparty: inv.counterparty.clone(), extracted_remark: String::new(),
        warn_label: String::new(), direction: inv.direction.clone(),
        raw: vec![], business_tags: vec![], normalized_summary: inv.summary.clone(),
    }
}

fn banktxn_to_unmatched(txn: &invoice_db::BankTransaction) -> UnmatchedItem {
    UnmatchedItem {
        date: txn.date.clone(), voucher_no: String::new(),
        summary: txn.summary.clone(), amount: txn.amount,
        counterparty: txn.counterparty.clone(), extracted_remark: String::new(),
        warn_label: String::new(), direction: txn.direction.clone(),
        raw: vec![], business_tags: vec![], normalized_summary: txn.summary.clone(),
    }
}

#[tauri::command]
pub async fn ai_match_invoice(
    unmatched_invoices: Vec<invoice_db::Invoice>,
    unmatched_bank: Vec<invoice_db::BankTransaction>,
) -> Result<AIResult, String> {
    let book_items: Vec<UnmatchedItem> = unmatched_invoices.iter().map(invoice_to_unmatched).collect();
    let bank_items: Vec<UnmatchedItem> = unmatched_bank.iter().map(banktxn_to_unmatched).collect();
    let session_id = uuid::Uuid::new_v4().to_string();
    ai_db::log("INFO", "ai_match", &format!("ai_match_invoice: book={}, bank={}", book_items.len(), bank_items.len()));
    run_ai_match(book_items, bank_items, session_id).await
}

#[tauri::command]
pub async fn ai_match_tax(
    unmatched_tax: Vec<invoice_db::TaxEntry>,
    unmatched_invoices: Vec<invoice_db::Invoice>,
) -> Result<AIResult, String> {
    let book_items: Vec<UnmatchedItem> = unmatched_invoices.iter().map(invoice_to_unmatched).collect();
    let bank_items: Vec<UnmatchedItem> = unmatched_tax.iter().map(|te| UnmatchedItem {
        date: te.date.clone(), voucher_no: te.voucher_no.clone(),
        summary: te.summary.clone(), amount: te.amount,
        counterparty: te.counterparty.clone(), extracted_remark: String::new(),
        warn_label: String::new(), direction: "in".into(),
        raw: vec![], business_tags: vec![], normalized_summary: te.summary.clone(),
    }).collect();
    let session_id = uuid::Uuid::new_v4().to_string();
    ai_db::log("INFO", "ai_match", &format!("ai_match_tax: book={}, bank={}", book_items.len(), bank_items.len()));
    run_ai_match(book_items, bank_items, session_id).await
}

#[tauri::command]
pub async fn ai_load_provider_config(provider:String)->Result<deepseek_client::AIConfig,String> {
    deepseek_client::load_provider_config(&provider)
}
