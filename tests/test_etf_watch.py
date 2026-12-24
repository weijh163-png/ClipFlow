"""Offline source and cache regressions for the embedded ETF adapter."""
import datetime as dt
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "stock-component"))
import etf_watch as watch


class EtfAdapterTests(unittest.TestCase):
    def test_public_feed_shapes_and_units(self):
        day = "2026-12-11"
        sh = {"result": [{"STAT_DATE": day, "SEC_CODE": "510300", "TOT_VOL": "5977578.77"}]}
        sz = [{"data": [{"size_date": day, "fund_code": "159915  ", "current_size": "6,202,745.49"}]}]
        self.assertEqual(watch.share_rows(sh, [day]), {"sh510300": {day: 5977578.77}})
        self.assertEqual(watch.share_rows(sz, [day], "sz159915"), {"sz159915": {day: 6202745.49}})
        self.assertFalse(watch.share_rows(sh, ["2026-12-10"]))
        self.assertFalse(watch.share_rows(sz, [day], "sz159919"))

    def test_quote_uses_cumulative_yuan_and_stops_at_close(self):
        rows = ["0930 4.060 97107 39425442.00", "0931 4.045 589051 238691102.00",
                "1200 4.000 0 400000000", "1500 4.067 0 4444856259", "1530 4.067 0 4447363036"]
        quote = {"data": {"sh510300": {"data": [{"date": "20261211", "data": rows}]}}}
        ticks = watch.parse_tape(quote, "sh510300")["2026-12-11"]
        self.assertEqual(len(ticks), 3)
        self.assertEqual(ticks[1][2], 238691102)
        self.assertEqual(ticks[-1], ["1500", 4.067, 4444856259])
        rows[1] = "0931 4.045 0 1"
        self.assertEqual(watch.parse_tape(quote, "sh510300"), {})

    def test_only_retry_the_failed_symbol_once(self):
        calls = []
        def unreliable(code):
            calls.append(code)
            if code == "sz159922" and calls.count(code) == 1:
                raise OSError
            return {"2026-12-14": [["1059", 4, 1e8]]}
        with watch.concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
            with patch.object(watch, "tape", side_effect=unreliable):
                result = watch.collect_tapes(pool, "2026-12-14")
        self.assertEqual(len(calls), len(watch.SYMBOLS) + 1)
        self.assertEqual(len(result), len(watch.SYMBOLS))
        self.assertEqual(calls.count("sz159922"), 2)

    def test_cache_replay_and_no_false_adjacent_dates(self):
        today = dt.datetime(2026,12,14,11,tzinfo=watch.CN)
        trading = {"2026-12-11": [["1500",4,1e9]], "2026-12-14": [["1059",4,1e8]]}
        with tempfile.TemporaryDirectory() as folder, patch.object(watch, "CACHE", Path(folder)/"snapshot.json"):
            state = watch.read_cache()
            state["series"][watch.CALENDAR] = {"2026-11-05":[["1500",4,1e9]]}
            with patch.object(watch, "tape", return_value=trading), patch.object(watch,"get_json",side_effect=OSError):
                self.assertEqual(watch.update(state,today), "")
            self.assertEqual(state["previous"], {"2026-12-14":"2026-12-11"})
            watch.save_cache(state)
            with patch.object(watch,"get_json",side_effect=OSError):
                self.assertTrue(watch.report(False)["cached"])
                self.assertTrue(watch.update(state,today))
            self.assertEqual(state["series"]["sh510300"],trading)
            self.assertEqual(len(state["fresh"]),0)
            watch.CACHE.write_text("broken",encoding="utf-8")
            self.assertEqual(watch.read_cache()["series"], {})


if __name__ == "__main__":
    unittest.main()
