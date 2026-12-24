use super::*;

// One close snapshot. Changing tabs or thresholds never reruns the market scan.
#[cfg(test)]
pub fn quick_selection(root: &Path, request: Pool) -> Result<Value> {
    selection_refresh(root, request, None, false)
}

// Price inputs and ranks are immutable within a generation. Recheck all current signals
// even on a warm poll because external risk files and the trading date can change.
pub fn selection_refresh(
    root: &Path,
    request: Pool,
    known: Option<&str>,
    prices_only: bool,
) -> Result<Value> {
    let market = read_only(&root.join("market-library/daily.sqlite3"))?;
    let mut roster = universe(market.as_ref(), &request)?;
    let total = roster.len();
    let signal_db = if prices_only {
        None
    } else {
        read_only(&index_path(root))?
    };
    let signals = signal_db
        .as_ref()
        .map(Connection::unchecked_transaction)
        .transpose()?;
    let mut patch = false;
    if request.scope == "market" && known.is_some() {
        if let (Some(index), Some(day), Some(generation)) = (
            signals.as_ref(),
            meta(market.as_ref(), "latest_session")?,
            meta(market.as_ref(), "market_odds_generation")?,
        ) {
            if generation.as_str() == known && day.is_string() {
                let mut stmt = index.prepare(
                    "SELECT DISTINCT code FROM structure_event
                    WHERE version=? AND family='market' AND period='day' AND confirmed=?",
                )?;
                let codes = stmt
                    .query_map(params![VERSION, day.as_str()], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<BTreeSet<_>>>()?;
                roster.retain(|code, _| codes.contains(code));
                patch = true;
            }
        }
    }
    let subset = (patch || matches!(request.scope.as_str(), "watch" | "hot"))
        .then(|| roster.keys().cloned().collect::<Vec<_>>());
    let basis = market_odds::snapshot(root, subset.as_deref())?;
    if patch && basis.header.as_ref().and_then(|h| h["generation"].as_str()) != known {
        return selection_refresh(root, request, None, false);
    }
    let empty = json!({"rows":[],"total":roster.len(),"fresh":false,"ready":false});
    let (Some(db), Some(header)) = (market.as_ref(), basis.header.as_ref()) else {
        return Ok(empty);
    };
    let Some(day) = header["session"].as_str() else {
        return Ok(empty);
    };
    let same_version = || -> Result<bool> {
        Ok(
            meta(Some(db), "market_odds_generation")?.as_ref() == header.get("generation")
                && meta(Some(db), "latest_session")?.as_ref() == header.get("session"),
        )
    };
    if !same_version()? {
        return Err("行情刚刚发生变化，请重新筛选".into());
    }
    let reference = meta(Some(db), "decline_reference")?.filter(|v| v["session"] == day);
    let mut rows = BTreeMap::new();
    let filter = subset.as_ref().map(serde_json::to_string).transpose()?;
    let mut stmt = db.prepare(if filter.is_some() {
        "SELECT code,facts FROM odds_close WHERE session=? AND signature=? AND code IN (SELECT value FROM json_each(?))"
    } else {
        "SELECT code,facts FROM odds_close WHERE session=? AND signature=?"
    })?;
    let mut cursor = if let Some(codes) = &filter {
        stmt.query(params![day, header["signature"].as_str(), codes])?
    } else {
        stmt.query(params![day, header["signature"].as_str()])?
    };
    while let Some(record) = cursor.next()? {
        let code: String = record.get(0)?;
        let Some(name) = roster.get(&code) else {
            continue;
        };
        let facts: Value = serde_json::from_str(record.get_ref(1)?.as_str()?)?;
        let Some(price) = facts["last"].as_f64().filter(|p| *p > 0.) else {
            continue;
        };
        if request.scope == "decline"
            && !(reference
                .as_ref()
                .is_some_and(|v| v["date"].is_string() && v["date"] == facts["base"])
                && facts["decline"].as_f64().is_some_and(|d| d > 0.30 + 1e-9))
        {
            continue;
        }
        let rank = basis
            .rows
            .get(&code)
            .filter(|r| r.market == exchange(&code));
        let name = rank.map_or(name.as_str(), |r| r.name.as_str());
        rows.insert(
            code.clone(),
            json!({"code":code,"name":name,"price":price,"odds":rank.map(|r| r.net),
            "rank":rank.and_then(|r|r.rank),"tied":rank.is_some_and(|r|r.tied),
            "target":facts["target"],"downside":facts["downside"],"stop":facts["stop"],"cost":facts["cost"],
            "d3":facts["3"],"d5":facts["5"],"d10":facts["10"],"d30":facts["30"],
            "d120":facts["120"],"d250":facts["250"]}),
        );
    }
    let stamp = daily_validation::stamp(Some(db), day)?;
    let mut ready = false;
    let mut history = Value::Null;
    let mut daily_grades = Vec::new();
    if let Some(index) = signals.as_ref() {
        if let Some(summary) = daily_validation::load(index, &stamp)? {
            ready = true;
            history = json!({"stocks":summary.stocks,"long":summary.long_history,
                "split":summary.baseline.split, "baseline":summary.baseline.test,
                "priority":summary.priority.test, "baselineDaily":summary.baseline.test_daily,
                "baselineGross":summary.baseline.test_gross,
                "patientTrain":summary.patient.history, "patientTest":summary.patient.test,
                "patientTrainDaily":summary.patient.history_daily,"patientTestDaily":summary.patient.test_daily,
                "simple":summary.simple,
                "baselineTrain":summary.baseline.history,"priorityDaily":summary.priority.test_daily});
            // The audit log only identifies which stocks to inspect. Use the current study,
            // never an obsolete revision from the log, to decide whether a signal exists.
            let mut stmt = index.prepare(if filter.is_some() {
                "SELECT code,study,fingerprint FROM structure_study AS s
                 WHERE version=?1 AND family='market' AND period='day' AND session=?2
                 AND code IN (SELECT value FROM json_each(?3))
                 AND EXISTS (SELECT 1 FROM structure_event AS e WHERE e.code=s.code
                     AND e.version=?1 AND e.family='market' AND e.period='day' AND e.confirmed=?2)"
            } else {
                "SELECT code,study,fingerprint FROM structure_study
                WHERE version=?1 AND family='market' AND period='day' AND session=?2
                AND code IN (SELECT code FROM structure_event WHERE version=?1 AND family='market'
                AND period='day' AND confirmed=?2)"
            })?;
            let mut cursor = if let Some(codes) = &filter {
                stmt.query(params![VERSION, day, codes])?
            } else {
                stmt.query(params![VERSION, day])?
            };
            while let Some(rec) = cursor.next()? {
                let code: String = rec.get(0)?;
                let Some(row) = rows.get_mut(&code) else {
                    continue;
                };
                let study: Study = serde_json::from_str(rec.get_ref(1)?.as_str()?)?;
                let Some((date, bytes)) = market_bars(Some(db), &code)? else {
                    continue;
                };
                if date != day
                    || format!("{:x}", Sha256::digest(&bytes)) != rec.get_ref(2)?.as_str()?
                {
                    continue;
                }
                let mut current = study.events.into_iter().filter(|e| e.confirmed == day);
                let mut buy = None;
                for e in current.by_ref() {
                    if matches!(e.level.as_str(), "S" | "S+" | "风险") && e.state == "已确认" {
                        if row["sell"].is_null() || e.level == "S+" {
                            row["sell"] = json!(e);
                        }
                    } else if structure::is_daily_buy(&e.kind) && e.state == "观察" {
                        buy = Some(e);
                    }
                }
                if basis.fresh && !row["sell"].is_null() {
                    let signal = &row["sell"];
                    let reason = match signal["kind"].as_str() {
                        Some("动能减弱") => "上涨动能减弱，警惕价格回落",
                        Some("支撑失守") => "收盘跌破原支撑，持仓需复核",
                        Some("震荡区失守") => "跌破整理区且未能收回",
                        _ if signal["level"] == "风险" => "存在重大风险，持仓需复核",
                        _ => "出现确认的卖出结构，持仓需复核",
                    };
                    row["simple"] = json!({"status":"sell","reason":reason});
                }
                if let Some(mut event) = buy {
                    let bars = decode(&bytes)?;
                    let name = row["name"].as_str().unwrap_or_default();
                    if basis.fresh && row["sell"].is_null() {
                        let decision = daily_validation::simple_decision(root, name, &event, &bars, &summary);
                        row["simple"] = decision;
                    }
                    let name = row["name"].as_str().unwrap_or_default();
                    if !row["sell"].is_null() {
                        event.reason = "同日有卖出或风险信号".into();
                    } else if !basis.fresh {
                        if let Some(last) = bars.last() {
                            match daily_validation::plan(&mut event, last, bars.len()) {
                                Ok(_) => daily_validation::review_cached(&mut event,&summary),
                                Err(reason) => event.reason = format!("缓存仅供回看 · {reason}"),
                            }
                        }
                    } else if let Err(reason) = daily_validation::grade(root, name, &mut event, &bars, &summary) {
                        event.level = "观察".into();
                        event.reason = reason.into();
                    } else {
                        daily_grades.push(event.clone());
                    }
                    if event.screening.is_some() { row["technical"] = json!(true); }
                    row["buy"] = json!(event);
                }
            }
        }
    }
    if !same_version()? || stamp != daily_validation::stamp(Some(db), day)? {
        return Err("行情更新中，请稍后重新筛选".into());
    }
    drop(signals);
    let archive_failed = remember_daily_grades(root, &daily_grades).is_err();
    let mut result = json!({"session":day,"total":total,"fresh":basis.fresh,"complete":basis.complete,
        "header":header,"history":history,"ready":ready,"archiveFailed":archive_failed});
    if patch {
        result["signalsOnly"] = json!(true);
    }
    result["rows"] = Value::Array(rows.into_values().collect());
    Ok(result)
}

#[test]
#[ignore = "local market copy, 2026-12-11"]
fn quick_selection_acceptance() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/buy-check-1213");
    market_odds::publish(&root)?;
    let mut cursor = 0;
    loop {
        let result = update(
            &root,
            Pool {
                scope: "market".into(),
                symbols: vec![],
                period: "day".into(),
                daily: true,
            },
            cursor,
        )?;
        cursor = result["next"].as_u64().unwrap() as usize;
        if cursor >= result["total"].as_u64().unwrap() as usize {
            break;
        }
    }
    let pool = || Pool {
        scope: "market".into(),
        symbols: vec![],
        period: "day".into(),
        daily: true,
    };
    let snap = quick_selection(&root, pool())?;
    let rows = snap["rows"].as_array().unwrap();
    assert_eq!(snap["session"], "2026-12-11");
    assert_eq!(snap["ready"], true);
    // Independently verify the fields against the original adjusted closes.
    let db = read_only(&root.join("market-library/daily.sqlite3"))?.unwrap();
    assert_eq!(snap["archiveFailed"], false);
    for row in rows.iter().filter(|row| row["buy"]["state"] == "日线通过") {
        let code = row["code"].as_str().unwrap();
        let (_, bytes) = market_bars(Some(&db), code)?.unwrap();
        let input = json!({"code":code,"exchange":exchange(code),"period":"day",
            "observed":Utc::now().to_rfc3339(),"raw":false,"major":false,"daily":true,
            "fullHistory":true,"bars":serde_json::from_reader::<_,Value>(ZlibDecoder::new(bytes.as_slice()))?});
        let mut study = chart(&root, serde_json::from_value(input.clone())?)?;
        let id = row["buy"]["id"].as_str().unwrap();
        let current = study.events.iter().find(|e| e.id == id).unwrap();
        assert_eq!(current.level, row["buy"]["level"]);
        if code == "300318" {
            fs::write(root.join("b-chart.json"), serde_json::to_vec(&input)?)?;
            fs::write(root.join("b-chart-study.json"), serde_json::to_vec(&study)?)?;
        }
        // Test the historical merge separately without fabricating another candle.
        study.through = Some("2026-12-14".into());
        let current = study.events.iter_mut().find(|e| e.id == id).unwrap();
        current.level = "买形".into();
        current.state = "历史回放".into();
        restore_grades(&root, code, cutoff("2026-12-10").unwrap(), &mut study)?;
        assert_eq!(
            study.events.iter().find(|e| e.id == id).unwrap().level,
            "买形"
        );
        restore_grades(&root, code, now(), &mut study)?;
        let restored = study.events.iter().find(|e| e.id == id).unwrap();
        assert_eq!(restored.level, row["buy"]["level"]);
        assert_eq!(restored.state, "历史评级");
        assert!(!restored.executable);
    }
    for row in rows.iter().step_by(47) {
        let (_, bytes) = market_bars(Some(&db), row["code"].as_str().unwrap())?.unwrap();
        let bars = decode(&bytes)?;
        for n in [3, 5, 10, 30, 120, 250] {
            let value = &row[format!("d{n}")];
            if bars.len() < n {
                assert!(value.is_null());
            } else {
                let high = bars
                    .iter()
                    .rev()
                    .take(n)
                    .map(|b| b.close)
                    .fold(0., f64::max);
                let expected = 1. - bars.last().unwrap().close / high;
                assert!((value.as_f64().unwrap() - expected).abs() < 1e-10);
            }
        }
    }
    for row in rows.iter().filter(|r| r["odds"].is_number()) {
        let adjusted = row["price"].as_f64().unwrap() * (1.0 + row["cost"].as_f64().unwrap());
        let check = (row["target"].as_f64().unwrap() - adjusted)
            / (adjusted - row["downside"].as_f64().unwrap());
        assert!((check - row["odds"].as_f64().unwrap()).abs() < 1e-8);
    }
    assert_eq!(
        rows.iter()
            .filter(|r| r["odds"].as_f64().is_some_and(|v| v >= 1.2))
            .count(),
        49
    );
    assert_eq!(
        rows.iter()
            .filter(|r| r["odds"].as_f64().is_some_and(|v| v >= 1.)
                && r["d120"].as_f64().is_some_and(|v| v >= 0.3))
            .count(),
        76
    );
    let buys = rows
        .iter()
        .filter(|r| r["buy"]["state"] == "日线通过")
        .count();
    let sells = rows.iter().filter(|r| !r["sell"].is_null()).count();
    println!(
        "quick={} bought_candidates={} sell_or_risk={}",
        rows.len(),
        buys,
        sells
    );
    assert!(sells > 0);
    assert!(rows
        .iter()
        .filter(|r| r["buy"]["state"] == "日线通过")
        .all(|r| matches!(r["buy"]["level"].as_str(), Some("B" | "B+"))
            && r["technical"] == true && r["buy"]["dailyConsistent"] == true
            && r["buy"]["outOfSampleMean"].as_f64().is_some_and(|m| m > 0.)));
    let technical = rows.iter().filter(|r| r["technical"] == true).count();
    let shapes = rows.iter().filter(|r| !r["buy"].is_null()).count();
    assert!(shapes > technical && technical > 0 && technical >= buys);
    if snap["fresh"] != true { assert_eq!(buys, 0); }
    let one = quick_selection(
        &root,
        Pool {
            scope: "watch".into(),
            symbols: vec!["600071".into()],
            ..pool()
        },
    )?;
    assert_eq!(one["rows"].as_array().unwrap().len(), 1);
    assert_eq!(one["rows"][0]["code"], "600071");
    for window in [3, 5, 10, 30, 120, 250] {
        let filter: Filter = serde_json::from_value(json!({
            "level":"up","window":"active","history":false,"executable":false,
            "oversold":true,"drawdown":0.03,"drawdownWindow":window,"sort":"signal"
        }))?;
        let filtered = candidates(&root, pool(), filter, 0)?;
        let field = format!("d{window}");
        let expected: BTreeSet<_> = rows
            .iter()
            .filter(|r| {
                r["buy"]["state"] == "日线通过"
                    && r[&field].as_f64().is_some_and(|v| v + 1e-11 >= 0.03)
            })
            .map(|r| r["code"].as_str().unwrap())
            .collect();
        let actual: BTreeSet<_> = filtered["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["code"].as_str().unwrap())
            .collect();
        assert_eq!(actual, expected, "drawdown window {window}");
    }
    super::super::spreadsheet(
        &root.join("drawdown.xlsx"),
        vec![(0..15).map(|n| n.to_string()).collect()],
        true,
    )
    .unwrap();
    fs::write(root.join("quick.json"), serde_json::to_vec(&snap)?)?;
    Ok(())
}

#[test]
#[ignore = "requires an isolated, prepared copy of the market library"]
fn selection_benchmark() -> Result<()> {
    let fixture = std::env::var("SELECTION_FIXTURE").unwrap_or_else(|_| "selection-perf-1217".into());
    assert!(!fixture.is_empty() && fixture.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(fixture);
    let pool = |scope: &str| Pool {
        scope: scope.into(),
        symbols: if scope == "watch" {
            vec!["600071".into(), "002384".into()]
        } else {
            vec![]
        },
        period: "day".into(),
        daily: true,
    };
    let run = std::env::var("SELECTION_BENCH").unwrap_or("current".into());
    let started = std::time::Instant::now();
    market_odds::publish(&root)?;
    let mut cursor = 0;
    loop {
        let progress = update(&root, pool("market"), cursor)?;
        cursor = progress["next"].as_u64().unwrap() as usize;
        if cursor >= progress["total"].as_u64().unwrap() as usize {
            break;
        }
    }
    println!("prepare {}ms", started.elapsed().as_millis());
    if run == "rebuild" {
        let market = read_only(&root.join("market-library/daily.sqlite3"))?;
        let session = meta(market.as_ref(), "latest_session")?.ok_or("missing session")?;
        finish_evidence(&root, session.as_str().ok_or("invalid session")?)?;
    }
    let mut generation = None;
    for scope in ["market", "watch", "decline", "poll"] {
        let mut timings = vec![];
        let mut first = vec![];
        for i in 0..9 {
            let start = std::time::Instant::now();
            assert!(!market_odds::needs_input(&root)?);
            let _info = market_odds::read(&root, &[])?;
            let snap = if scope == "poll" {
                selection_refresh(&root, pool("market"), generation.as_deref(), false)?
            } else {
                quick_selection(&root, pool(scope))?
            };
            if scope == "market" {
                generation = snap["header"]["generation"].as_str().map(str::to_owned);
            }
            let bytes = serde_json::to_vec(&snap)?;
            timings.push(start.elapsed().as_micros());
            if i == 0 {
                assert_eq!(snap["ready"], true);
                println!(
                    "{scope} day={} rows={} bytes={} first={}us",
                    snap["session"],
                    snap["rows"].as_array().unwrap().len(),
                    bytes.len(),
                    timings[0]
                );
                first = bytes;
                fs::write(root.join(format!("{run}-{scope}.json")), &first)?;
            } else {
                assert!(first == bytes);
            }
        }
        timings.sort();
        println!("{scope} median={}us max={}us", timings[4], timings[8]);
    }
    let prices = selection_refresh(&root, pool("market"), None, true)?;
    assert_eq!(prices["ready"], false);
    let full = selection_refresh(&root, pool("market"), Some("not-current"), false)?;
    assert_eq!(
        prices["rows"].as_array().unwrap().len(),
        full["rows"].as_array().unwrap().len()
    );
    let patch = selection_refresh(&root, pool("market"), generation.as_deref(), false)?;
    assert_eq!(patch["signalsOnly"], true);
    assert!(full.get("signalsOnly").is_none());
    let changes: BTreeMap<_, _> = patch["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["code"].as_str().unwrap(), r))
        .collect();
    for row in full["rows"].as_array().unwrap() {
        if let Some(item) = changes.get(row["code"].as_str().unwrap()) {
            assert_eq!(row, *item);
        } else {
            assert!(row["buy"].is_null() && row["sell"].is_null());
        }
    }
    Ok(())
}
